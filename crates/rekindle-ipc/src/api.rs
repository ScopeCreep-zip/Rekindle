//! The public form of the Host's requests: each by its name, with its
//! fields as JSON. The bus stays private, since both its ends must be of one
//! build; what a script names here goes through a client of this build.
//!
//! [`IpcRequest`] is the one list. Its own `Deserialize` declares every
//! action and its fields, and [`Route`] follows a name to its request, so a
//! new request is an action with nothing else written. Who may send one is
//! the Host's to say, as for any client.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use rekindle_types::intent::{kind_of, Classified, IntentClass};
use rekindle_types::subscription_events::SubscriptionEvent;
use serde::de::value::StrDeserializer;
use serde::de::{
    self, Deserialize, DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error as _,
    IgnoredAny, IntoDeserializer, MapAccess, VariantAccess, Visitor,
};
use serde::Serialize;
use serde_json::Value;

use crate::protocol::{
    DisappearingRequest, DmRequest, DraftRequest, FactorRequest, FollowingRequest, FriendRequest,
    GameRequest, GroupCallRequest, GroupDmRequest, HostRequest, IdentityRequest, IpcRequest,
    LobbyRequest, NodeRequest, OutboxRequest, PreferencesRequest, PresenceRequest, ProfileRequest,
    QuickWipeRequest, ReadingRequest, ServersRequest, SkinRequest, TransferRequest, VoiceRequest,
    WorkspaceRequest,
};

/// The version of this contract. A new action or optional field keeps it; an
/// action or field that goes, or means something else, raises it.
pub const API_VERSION: u32 = 1;

/// Requests that change what their own connection hears. The client that
/// carries an action makes them itself, for the events a script asks for.
const OF_A_CONNECTION: [&str; 2] = ["Subscribe", "Unsubscribe"];

/// One action a script can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiAction {
    /// What it is about and what it does: `dm.send`.
    pub name: String,
    /// Its request's own name, as the audit log has it.
    #[serde(skip)]
    pub request: &'static str,
    /// What its input holds, by name.
    pub fields: &'static [&'static str],
    /// How deliberate the Host takes it to be at the least; facts can raise
    /// it. `None` for one that is no intent, such as a read.
    pub class: Option<IntentClass>,
    /// The variants that lead to its request.
    #[serde(skip)]
    path: Vec<&'static str>,
}

/// Why a name and an input are no request. An input can hold a secret, so
/// nothing of it is repeated.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error("there is no action of that name")]
    UnknownAction,
    #[error("the input has a field that {action} does not take; it takes: {}", listed(.takes))]
    UnknownField {
        action: &'static str,
        takes: &'static [&'static str],
    },
    #[error(
        "the input is not what {action} takes, at line {line}, column {column}; fields not \
         given: {}", listed(.absent)
    )]
    Input {
        action: &'static str,
        line: usize,
        column: usize,
        absent: Vec<&'static str>,
    },
}

fn listed(names: &[&str]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

/// Every action, in the order the requests are declared.
#[must_use]
pub fn actions() -> &'static [ApiAction] {
    static ACTIONS: LazyLock<Vec<ApiAction>> = LazyLock::new(|| {
        let mut found = Vec::new();
        explore(&mut Vec::new(), "", &mut found);
        found
    });
    &ACTIONS
}

/// The action called `name`.
///
/// # Errors
/// There is none.
pub fn action(name: &str) -> Result<&'static ApiAction, ApiError> {
    actions()
        .iter()
        .find(|action| action.name == name)
        .ok_or(ApiError::UnknownAction)
}

/// The actions of one variant of [`IpcRequest`].
#[cfg(test)]
pub(crate) fn in_domain(domain: &str) -> impl Iterator<Item = &'static ApiAction> + '_ {
    actions()
        .iter()
        .filter(move |action| action.path.first() == Some(&domain))
}

/// The request that the action `name` with `input` is. `input` is a JSON
/// object of its fields; `None` gives none.
///
/// # Errors
/// There is no such action, or `input` is not what it takes.
pub fn request(name: &str, input: Option<&str>) -> Result<IpcRequest, ApiError> {
    let action = action(name)?;
    let text = input.unwrap_or("{}");
    let refused = |error: &serde_json::Error, absent| ApiError::Input {
        action: &action.name,
        line: error.line(),
        column: error.column(),
        absent,
    };
    // A field no one reads would be ignored in silence.
    let Given(given) = serde_json::from_str(text).map_err(|error| refused(&error, Vec::new()))?;
    if given
        .iter()
        .any(|field| !action.fields.contains(&field.as_str()))
    {
        return Err(ApiError::UnknownField {
            action: &action.name,
            takes: action.fields,
        });
    }
    // Serde writes a request that is only a name as null, and one whose
    // fields are none as an empty object.
    let text = match shape(&action.path) {
        Shape::Nothing => "null",
        Shape::Fields(_) | Shape::Domain(_) | Shape::Other => text,
    };
    let mut json = serde_json::Deserializer::from_str(text);
    IpcRequest::deserialize(Route {
        path: &action.path,
        inner: &mut json,
    })
    .map_err(|error| {
        let absent = action.fields.iter().copied();
        let absent = absent.filter(|field| !given.contains(*field)).collect();
        refused(&error, absent)
    })
}

/// The name of every event, in the order they are declared: what it is
/// about, and what happened when more than one thing can: `friend.accepted`.
#[must_use]
pub fn events() -> &'static [String] {
    static EVENTS: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut names = Vec::new();
        for &family in declared::<SubscriptionEvent>(&[]).variants() {
            let about = snake_case(family);
            let happened = declared::<SubscriptionEvent>(&[family]).variants();
            if happened.is_empty() {
                names.push(about);
            } else {
                let named = |what: &&str| format!("{about}.{}", snake_case(what));
                names.extend(happened.iter().map(named));
            }
        }
        names
    });
    &EVENTS
}

/// The name of `event`, and its fields as JSON.
///
/// # Errors
/// It does not serialize.
pub fn named(event: &SubscriptionEvent) -> Result<(String, Value), serde_json::Error> {
    let (family, inner) = tagged(serde_json::to_value(event)?);
    let about = snake_case(&family);
    if events().contains(&about) {
        return Ok((about, inner));
    }
    let (what, fields) = tagged(inner);
    Ok((format!("{about}.{}", snake_case(&what)), fields))
}

/// The variant an enum's JSON names, and what it holds.
fn tagged(value: Value) -> (String, Value) {
    match value {
        Value::String(variant) => (variant, Value::Object(serde_json::Map::new())),
        Value::Object(held) => held.into_iter().next().unwrap_or_default(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => {
            (String::new(), Value::Null)
        }
    }
}

/// The fields an input gives. Their values are passed over, not kept.
struct Given(BTreeSet<String>);

impl<'de> Deserialize<'de> for Given {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Given;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Given, M::Error> {
                let mut fields = BTreeSet::new();
                while let Some((field, IgnoredAny)) = map.next_entry()? {
                    fields.insert(field);
                }
                Ok(Given(fields))
            }
        }
        deserializer.deserialize_map(Fields)
    }
}

/// The public name of the request `request` that `path` leads to: what it is
/// about, which is its domain, and what it does, without its domain again.
fn public_name(path: &[&str], request: &str) -> String {
    let (about, domain) = match path {
        // The requests about sessions: the Host's word for what holds one.
        ["Workspace", _, ..] => ("Session", "Workspace"),
        [domain, _, ..] => (*domain, *domain),
        // One that stands alone is about the Host itself.
        [] | [_] => ("Host", ""),
    };
    let does = request.strip_prefix(domain).unwrap_or(request);
    format!("{}.{}", snake_case(about), snake_case(does))
}

fn snake_case(name: &str) -> String {
    let mut snake = String::with_capacity(name.len() + 4);
    for letter in name.chars() {
        if letter.is_ascii_uppercase() && !snake.is_empty() {
            snake.push('_');
        }
        snake.push(letter.to_ascii_lowercase());
    }
    snake
}

/// The names of the requests of a domain whose requests are types, in the
/// order of its variants: each states its own, and its variant is shorter.
/// Every other domain's variants are named as their requests are.
fn typed_names(domain: &str) -> Option<&'static [&'static str]> {
    Some(match domain {
        "Dm" => DmRequest::NAMES,
        "Outbox" => OutboxRequest::NAMES,
        "Disappearing" => DisappearingRequest::NAMES,
        "GroupDm" => GroupDmRequest::NAMES,
        "Lobby" => LobbyRequest::NAMES,
        "Identity" => IdentityRequest::NAMES,
        "Node" => NodeRequest::NAMES,
        "QuickWipe" => QuickWipeRequest::NAMES,
        "Factor" => FactorRequest::NAMES,
        "Skin" => SkinRequest::NAMES,
        "Friend" => FriendRequest::NAMES,
        "Voice" => VoiceRequest::NAMES,
        "Presence" => PresenceRequest::NAMES,
        "Profile" => ProfileRequest::NAMES,
        "Preferences" => PreferencesRequest::NAMES,
        "Game" => GameRequest::NAMES,
        "Reading" => ReadingRequest::NAMES,
        "Following" => FollowingRequest::NAMES,
        "Draft" => DraftRequest::NAMES,
        "Workspace" => WorkspaceRequest::NAMES,
        "Transfer" => TransferRequest::NAMES,
        "Servers" => ServersRequest::NAMES,
        "GroupCall" => GroupCallRequest::NAMES,
        "Host" => HostRequest::NAMES,
        _ => return None,
    })
}

/// Add every action at or below `path` to `found`; `name` is the one's there.
fn explore(path: &mut Vec<&'static str>, name: &'static str, found: &mut Vec<ApiAction>) {
    let fields = match shape(path) {
        Shape::Domain(variants) => {
            let names = path.last().and_then(|domain| typed_names(domain));
            for (&variant, &name) in variants.iter().zip(names.unwrap_or(variants)) {
                if !OF_A_CONNECTION.contains(&name) {
                    path.push(variant);
                    explore(path, name, found);
                    path.pop();
                }
            }
            return;
        }
        Shape::Fields(fields) => fields,
        Shape::Nothing | Shape::Other => &[],
    };
    let class = match kind_of(name) {
        Some(Classified::Intent(kind)) => Some(kind.base_class()),
        Some(Classified::NotAnIntent) | None => None,
    };
    found.push(ApiAction {
        name: public_name(path, name),
        request: name,
        fields,
        class,
        path: path.clone(),
    });
}

/// What is declared where a path ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// A choice of these.
    Domain(&'static [&'static str]),
    /// A request with these fields.
    Fields(&'static [&'static str]),
    /// A request with none.
    Nothing,
    /// Neither: no request is declared like it.
    Other,
}

impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a declaration, not a value")
    }
}

impl std::error::Error for Shape {}

impl de::Error for Shape {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self::Other
    }
}

fn shape(path: &[&'static str]) -> Shape {
    declared::<IpcRequest>(path)
}

impl Shape {
    /// What there is to choose from.
    fn variants(self) -> &'static [&'static str] {
        match self {
            Self::Domain(variants) => variants,
            Self::Fields(_) | Self::Nothing | Self::Other => &[],
        }
    }
}

/// What `T` declares where `path` ends.
fn declared<T: DeserializeOwned>(path: &[&'static str]) -> Shape {
    match T::deserialize(Route {
        path,
        inner: Declared,
    }) {
        Ok(_) => Shape::Nothing,
        Err(shape) => shape,
    }
}

/// Answers what is asked for with its declaration, as the error.
struct Declared;

impl<'de> Deserializer<'de> for Declared {
    type Error = Shape;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Shape> {
        Err(Shape::Other)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Shape> {
        Err(Shape::Domain(variants))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Shape> {
        Err(Shape::Fields(fields))
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: V,
    ) -> Result<V::Value, Shape> {
        Err(Shape::Nothing)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit newtype_struct seq tuple tuple_struct map
        identifier ignored_any
    }
}

/// Chooses the variants of `path`, one enum inside the other, and reads what
/// the last of them holds from `inner`.
struct Route<'p, D> {
    path: &'p [&'static str],
    inner: D,
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Route<'_, D> {
    type Error = D::Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, D::Error> {
        Err(D::Error::custom("a path leads through enums alone"))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, D::Error> {
        match self.path.split_first() {
            Some((&variant, rest)) => visitor.visit_enum(Step {
                variant,
                rest: Route {
                    path: rest,
                    inner: self.inner,
                },
            }),
            None => self.inner.deserialize_enum(name, variants, visitor),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

/// One variant of the path, and the way on from it.
struct Step<'p, D> {
    variant: &'static str,
    rest: Route<'p, D>,
}

impl<'de, 'p, D: Deserializer<'de>> EnumAccess<'de> for Step<'p, D> {
    type Error = D::Error;
    type Variant = Route<'p, D>;

    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Self::Variant), D::Error> {
        let variant: StrDeserializer<'_, D::Error> = self.variant.into_deserializer();
        Ok((seed.deserialize(variant)?, self.rest))
    }
}

impl<'de, D: Deserializer<'de>> VariantAccess<'de> for Route<'_, D> {
    type Error = D::Error;

    fn unit_variant(self) -> Result<(), D::Error> {
        Ok(())
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, D::Error> {
        if self.path.is_empty() {
            seed.deserialize(self.inner)
        } else {
            seed.deserialize(self)
        }
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, _: V) -> Result<V::Value, D::Error> {
        Err(D::Error::custom("no request is a tuple"))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, D::Error> {
        self.inner.deserialize_struct("", fields, visitor)
    }
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;
