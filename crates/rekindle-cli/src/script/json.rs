//! JSON conversion exposed to Lua scripts.

use mlua::serde::SerializeOptions;
use mlua::{Lua, LuaSerdeExt, Table, Value};

pub(super) fn install(lua: &Lua) -> mlua::Result<Table> {
    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|lua, (value, options): (Value, Option<Table>)| {
            let result = (|| {
                let indent = options
                    .map(|options| options.get::<Option<bool>>("indent"))
                    .transpose()?
                    .flatten()
                    .unwrap_or(false);
                let value = to_json(lua, value)?;
                let text = if indent {
                    serde_json::to_string_pretty(&value)
                } else {
                    serde_json::to_string(&value)
                }
                .map_err(mlua::Error::external)?;
                lua.create_string(text).map(Value::String)
            })();
            Ok(answer(result))
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(|lua, text: String| {
            let result = (|| {
                from_json(
                    lua,
                    serde_json::from_str(&text).map_err(mlua::Error::external)?,
                )
            })();
            Ok(answer(result))
        })?,
    )?;
    json.set(
        "array",
        lua.create_function(|lua, list: Option<Table>| {
            let list = list.map_or_else(|| lua.create_table(), Ok)?;
            list.set_metatable(Some(lua.array_metatable()))?;
            Ok(list)
        })?,
    )?;
    Ok(json)
}

fn answer(result: mlua::Result<Value>) -> (Value, Option<String>) {
    match result {
        Ok(value) => (value, None),
        Err(error) => (Value::Nil, Some(error.to_string())),
    }
}

/// `value` as a script reads it: null is nil, and a null in an array is dropped.
pub(super) fn from_json(lua: &Lua, mut value: serde_json::Value) -> mlua::Result<Value> {
    drop_array_nulls(&mut value);
    lua.to_value_with(
        &value,
        SerializeOptions::new()
            .serialize_none_to_null(false)
            .serialize_unit_to_null(false),
    )
}

/// A table is a JSON array when its keys are 1 to n, or when `json.array` made
/// it one: an empty table does not say which it is, and is an object.
pub(super) fn to_json(lua: &Lua, value: Value) -> mlua::Result<serde_json::Value> {
    convert(lua, value, 128)
}

fn convert(lua: &Lua, value: Value, remaining: usize) -> mlua::Result<serde_json::Value> {
    let Value::Table(table) = value else {
        return lua.from_value(value);
    };
    let remaining = remaining.checked_sub(1).ok_or_else(|| {
        mlua::Error::runtime("JSON table nesting exceeds 128 levels or contains a cycle")
    })?;
    let entries = table
        .pairs::<Value, Value>()
        .collect::<mlua::Result<Vec<_>>>()?;
    let length = entries.len();
    let max_index = f64::from(
        u32::try_from(length)
            .map_err(|_| mlua::Error::runtime("JSON table has too many entries"))?,
    );
    let sequence = length > 0 && entries.iter().all(|(key, _)| {
        matches!(key, Value::Integer(index) if usize::try_from(*index).is_ok_and(|index| index > 0 && index <= length))
        || matches!(key, Value::Number(index) if *index >= 1.0 && index.fract() == 0.0 && *index <= max_index)
    });
    let array = table.metatable() == Some(lua.array_metatable());
    if array && length > 0 && !sequence {
        return Err(mlua::Error::runtime(
            "the keys of an array are 1 to its length",
        ));
    }
    if sequence || array {
        let mut values = Vec::with_capacity(length);
        for index in 1..=length {
            values.push(convert(lua, table.raw_get(index)?, remaining)?);
        }
        return Ok(serde_json::Value::Array(values));
    }
    let mut values = serde_json::Map::new();
    for (key, value) in entries {
        let key = match key {
            Value::String(key) => key.to_str()?.to_owned(),
            Value::Integer(key) => key.to_string(),
            Value::Number(key) if key.is_finite() => key.to_string(),
            _ => {
                return Err(mlua::Error::runtime(
                    "JSON object keys must be strings or numbers",
                ));
            }
        };
        if values
            .insert(key, convert(lua, value, remaining)?)
            .is_some()
        {
            return Err(mlua::Error::runtime(
                "JSON object keys collide after conversion",
            ));
        }
    }
    Ok(serde_json::Value::Object(values))
}

// Lua sequences cannot retain nil entries; compact every nested JSON array.
fn drop_array_nulls(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(values) => {
            values.retain(|value| !value.is_null());
            for value in values {
                drop_array_nulls(value);
            }
        }
        serde_json::Value::Object(values) => {
            for value in values.values_mut() {
                drop_array_nulls(value);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
