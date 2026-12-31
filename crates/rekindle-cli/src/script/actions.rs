//! Actions a script defines: `rekindle.action` and `rekindle.invoke`. One
//! that it did not define is the Host's, when the interface has it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use mlua::{Function, Lua, Table, Value};

use super::runtime::Runtime;
use super::{errors, json, say};

/// How deep actions can invoke each other.
const MAX_INVOKE_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    String,
    Number,
    Integer,
    Boolean,
    Object,
    Array,
    Any,
}

struct Argument {
    kind: Kind,
    optional: bool,
}

struct Action {
    run: Function,
    /// `None` takes whatever it is given.
    arguments: Option<BTreeMap<String, Argument>>,
}

pub(super) struct Actions {
    runtime: Rc<Runtime>,
    /// What runs an action of the Host: `rekindle.call`.
    host: Function,
    defined: RefCell<BTreeMap<String, Rc<Action>>>,
    depth: Cell<usize>,
}

/// One more level, until this is dropped.
struct Level<'a>(&'a Cell<usize>);

impl<'a> Level<'a> {
    fn enter(depth: &'a Cell<usize>) -> Option<Self> {
        let deeper = depth.get() + 1;
        (deeper <= MAX_INVOKE_DEPTH).then(|| {
            depth.set(deeper);
            Self(depth)
        })
    }
}

impl Drop for Level<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

/// Give `rekindle` what defines and runs actions.
pub(super) fn install(
    lua: &Lua,
    rekindle: &Table,
    runtime: &Rc<Runtime>,
    host: Function,
) -> mlua::Result<()> {
    let actions = Rc::new(Actions {
        runtime: Rc::clone(runtime),
        host,
        defined: RefCell::default(),
        depth: Cell::new(0),
    });
    let defining = Rc::clone(&actions);
    rekindle.set(
        "action",
        lua.create_function(move |_, definition: Table| defining.define(&definition))?,
    )?;
    rekindle.set(
        "invoke",
        lua.create_async_function(move |lua, (name, args): (String, Option<Table>)| {
            let actions = Rc::clone(&actions);
            async move {
                Ok(match actions.invoke(&lua, &name, args).await? {
                    Ok(result) => (result, None),
                    Err(why) => (Value::Nil, Some(why)),
                })
            }
        })?,
    )
}

impl Actions {
    fn define(&self, definition: &Table) -> mlua::Result<()> {
        if self.runtime.is_loaded() {
            return Err(mlua::Error::runtime(
                "actions are defined while the script loads, not from a handler or a timer",
            ));
        }
        for pair in definition.pairs::<String, Value>() {
            let (field, _) = pair?;
            match field.as_str() {
                "name" | "title" | "run" | "description" | "category" | "keywords" | "args"
                | "repeats" => {}
                _ => say("WARN", &format!("an action has no field {field}")),
            }
        }
        let name: String = required(definition, "name")?;
        let allowed = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
        if name.is_empty() || !name.bytes().all(allowed) {
            return Err(mlua::Error::runtime(
                "an action's name is lowercase letters, digits and underscores",
            ));
        }
        // A palette shows it by this; here it is only asked to be there.
        let _: String = required(definition, "title")?;
        let action = Action {
            run: required(definition, "run")?,
            arguments: definition
                .get::<Option<Table>>("args")?
                .map(|args| arguments(&args))
                .transpose()?,
        };
        let mut defined = self.defined.borrow_mut();
        if defined.contains_key(&name) {
            return Err(mlua::Error::runtime(format!(
                "the action {name} is defined twice"
            )));
        }
        defined.insert(name, Rc::new(action));
        Ok(())
    }

    /// What the action returned, or why it did not.
    async fn invoke(
        &self,
        lua: &Lua,
        name: &str,
        args: Option<Table>,
    ) -> mlua::Result<Result<Value, String>> {
        let Some(_level) = Level::enter(&self.depth) else {
            return Ok(Err(format!(
                "actions invoke each other more than {MAX_INVOKE_DEPTH} deep"
            )));
        };
        let action = self.defined.borrow().get(name).map(Rc::clone);
        let Some(action) = action else {
            // `rekindle.call` returns why it did not run beside its answer.
            let called = errors::attempt(lua, &self.host, (name, args)).await?;
            return called.map_or_else(
                |why| Ok(Err(why)),
                |answer| {
                    let (answer, why) = lua.unpack_multi::<(Value, Option<String>)>(answer)?;
                    Ok(why.map_or(Ok(answer), Err))
                },
            );
        };
        let args = args.map_or_else(|| lua.create_table(), Ok)?;
        if let Some(declared) = &action.arguments {
            if let Err(why) = check(lua, declared, &args)? {
                return Ok(Err(why));
            }
        }
        let context = lua.create_table()?;
        context.set("origin", "action")?;
        let ran = errors::attempt(lua, &action.run, (context, args)).await?;
        Ok(ran.map(|mut returned| returned.pop_front().unwrap_or_default()))
    }
}

fn required<T: mlua::FromLua>(definition: &Table, field: &str) -> mlua::Result<T> {
    definition
        .get::<Option<T>>(field)?
        .ok_or_else(|| mlua::Error::runtime(format!("an action needs a {field}")))
}

/// The types an action names its arguments with.
fn arguments(declared: &Table) -> mlua::Result<BTreeMap<String, Argument>> {
    let mut arguments = BTreeMap::new();
    for pair in declared.pairs::<String, Value>() {
        let (name, kind) = pair?;
        let named = match &kind {
            Value::String(kind) => kind.to_string_lossy(),
            _ => String::new(),
        };
        let (kind, optional) = named
            .strip_suffix('?')
            .map_or((named.as_str(), false), |kind| (kind, true));
        let kind = match kind {
            "string" => Kind::String,
            "number" => Kind::Number,
            "integer" => Kind::Integer,
            "boolean" => Kind::Boolean,
            "object" => Kind::Object,
            "array" => Kind::Array,
            "any" => Kind::Any,
            _ => {
                return Err(mlua::Error::runtime(format!(
                    "the argument {name} is a string, number, integer, boolean, object, array \
                     or any, with a ? when it can be left out"
                )));
            }
        };
        arguments.insert(name, Argument { kind, optional });
    }
    Ok(arguments)
}

/// Whether `args` are what is declared, and if not, why.
fn check(
    lua: &Lua,
    declared: &BTreeMap<String, Argument>,
    args: &Table,
) -> mlua::Result<Result<(), String>> {
    for pair in args.pairs::<Value, Value>() {
        let (name, _) = pair?;
        let name = name.to_string()?;
        if !declared.contains_key(&name) {
            return Ok(Err(format!("it takes no argument {name}")));
        }
    }
    for (name, argument) in declared {
        let value: Value = args.get(name.as_str())?;
        if value.is_nil() {
            if argument.optional {
                continue;
            }
            return Ok(Err(format!("the argument {name} is missing")));
        }
        if !argument.kind.is_of(lua, &value)? {
            return Ok(Err(format!(
                "the argument {name} is not {}",
                argument.kind.a()
            )));
        }
    }
    Ok(Ok(()))
}

impl Kind {
    fn is_of(self, lua: &Lua, value: &Value) -> mlua::Result<bool> {
        Ok(match (self, value) {
            (Self::Any, _)
            | (Self::String, Value::String(_))
            | (Self::Number, Value::Integer(_) | Value::Number(_))
            | (Self::Integer, Value::Integer(_))
            | (Self::Boolean, Value::Boolean(_)) => true,
            (Self::Integer, Value::Number(number)) => number.fract() == 0.0,
            // An empty table is either: nothing in it says which.
            (Self::Object | Self::Array, Value::Table(table)) => {
                let array = json::to_json(lua, value.clone())?.is_array();
                table.is_empty() || array == (self == Self::Array)
            }
            _ => false,
        })
    }

    const fn a(self) -> &'static str {
        match self {
            Self::String => "a string",
            Self::Number => "a number",
            Self::Integer => "an integer",
            Self::Boolean => "a boolean",
            Self::Object => "an object",
            Self::Array => "an array",
            Self::Any => "anything",
        }
    }
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;
