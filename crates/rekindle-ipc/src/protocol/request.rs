//! A request and its answer are one thing. Each request is a type of its
//! own, and that type says what answers it, what it is called, which lane it
//! runs in, and who may send it. Nothing about a request is written
//! anywhere else, so an asker cannot read its answer as another type, and
//! the Host cannot answer it with one.
//!
//! The domain enums (`FriendRequest`, …) stay: they are the closed set the
//! gate, validation and the audit log match over, and their order is the
//! wire. A variant holds its request's type.

use std::future::Future;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{AgentCapability, IpcRequest, IpcResponse, Lane};
use crate::message::SecurityLevel;

/// One request the Host answers.
pub trait Request: Into<IpcRequest> + Send + 'static {
    /// What a successful answer is. `()` when the request only acts.
    type Answer: Serialize + DeserializeOwned + Send + 'static;
    /// Its name in the audit log and the intent table: never its fields.
    const NAME: &'static str;
    /// How it may overlap the requests in flight with it.
    const LANE: Lane;
    /// The clearance the sending connection needs.
    const CLEARANCE: SecurityLevel;
    /// What an agent needs to send it; `None` when no agent may.
    const AGENT: Option<AgentCapability>;

    /// The three facts every registry reads, together.
    #[must_use]
    fn class() -> (&'static str, Lane, SecurityLevel) {
        (Self::NAME, Self::LANE, Self::CLEARANCE)
    }
}

/// Why a request was not answered: the Host's code, its words, and what the
/// user can do. Its words name no key, no name the user chose and no
/// message text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: u32,
    pub message: String,
    pub remediation: Option<String>,
}

impl Refusal {
    #[must_use]
    pub fn new(code: u32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            remediation: None,
        }
    }
}

impl Refusal {
    /// The refusal `response` is. Host helpers shared with requests that
    /// are not types yet (the state check, the identity errors) answer a
    /// whole response; a handler passes theirs through here. They return
    /// `Refusal` themselves once the last such request is a type, and this
    /// goes then.
    #[must_use]
    pub fn of(response: IpcResponse) -> Self {
        match response {
            IpcResponse::Error {
                code,
                message,
                remediation,
            } => Self {
                code,
                message,
                remediation,
            },
            IpcResponse::Ok { .. } | IpcResponse::IntentRequired(_) => {
                Self::new(500, "a refusal was expected and another answer came")
            }
        }
    }
}

impl From<Refusal> for IpcResponse {
    fn from(refusal: Refusal) -> Self {
        Self::Error {
            code: refusal.code,
            message: refusal.message,
            remediation: refusal.remediation,
        }
    }
}

/// What answers `R`. The Host implements it once for each request of a
/// domain; a domain's route calls it for every variant, so a request with
/// no handler, or a handler that answers another type, does not compile.
pub trait Handle<R: Request> {
    /// Answer `request`.
    ///
    /// # Errors
    /// The request was refused or failed.
    fn handle(&self, request: R) -> impl Future<Output = Result<R::Answer, Refusal>> + Send;
}

/// `handler`'s answer to `request`, as the response the bus carries: the
/// one place a typed answer becomes JSON.
pub async fn answer<R: Request, H: Handle<R> + Sync>(handler: &H, request: R) -> IpcResponse {
    match handler.handle(request).await {
        Ok(value) => IpcResponse::ok(&value),
        Err(refusal) => refusal.into(),
    }
}

/// A response read as `R`'s answer: the one place JSON becomes a typed
/// answer. `Err` holds the response when it is not a success, for the
/// caller to render (a refusal, or a review to commit).
///
/// # Errors
/// The response is not a success, or its value is not `R::Answer`.
pub fn read<R: Request>(response: IpcResponse) -> Result<R::Answer, NoAnswer> {
    match response {
        IpcResponse::Ok { data, .. } => serde_json::from_value(data).map_err(|_| NoAnswer::Shape),
        other => Err(NoAnswer::Response(Box::new(other))),
    }
}

/// Declare one request: its type, and everything about it, in one item.
///
/// ```ignore
/// request! {
///     /// Accept the pending request from `public_key`.
///     #[derive(Debug)]
///     Accept { public_key: String },
///     "FriendAccept", Write, Authenticated, Some(AgentCapability::FriendsWrite) => ()
/// }
/// ```
///
/// A request that may carry a secret leaves `#[derive(Debug)]` out and
/// writes its `Debug` by hand.
///
/// Fields after a `;` are the Host's own: private, never on the wire
/// (`#[serde(skip)]`), and absent (`Default`) in a request as a client
/// sends it. Only code in the request's module can set one.
macro_rules! request {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($(#[$field_meta:meta])* $field:ident : $ty:ty),+ ;
            $($(#[$own_meta:meta])* $own:ident : $own_ty:ty),+ $(,)?
        },
        $wire:literal, $lane:ident, $clearance:ident, $agent:expr => $answer:ty
    ) => {
        $(#[$meta])*
        #[derive(Clone, serde::Serialize, serde::Deserialize)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)+
            $($(#[$own_meta])* #[serde(skip)] $own: $own_ty,)+
        }
        request!(@facts $name, $wire, $lane, $clearance, $agent => $answer);
    };
    (
        $(#[$meta:meta])*
        $name:ident { $($(#[$field_meta:meta])* $field:ident : $ty:ty),+ $(,)? },
        $wire:literal, $lane:ident, $clearance:ident, $agent:expr => $answer:ty
    ) => {
        $(#[$meta])*
        #[derive(Clone, serde::Serialize, serde::Deserialize)]
        pub struct $name { $($(#[$field_meta])* pub $field: $ty),+ }
        request!(@facts $name, $wire, $lane, $clearance, $agent => $answer);
    };
    (
        $(#[$meta:meta])*
        $name:ident,
        $wire:literal, $lane:ident, $clearance:ident, $agent:expr => $answer:ty
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
        pub struct $name;
        request!(@facts $name, $wire, $lane, $clearance, $agent => $answer);
    };
    (@facts $name:ident, $wire:literal, $lane:ident, $clearance:ident, $agent:expr => $answer:ty) => {
        impl $crate::protocol::Request for $name {
            type Answer = $answer;
            const NAME: &'static str = $wire;
            const LANE: $crate::protocol::Lane = $crate::protocol::Lane::$lane;
            const CLEARANCE: $crate::message::SecurityLevel =
                $crate::message::SecurityLevel::$clearance;
            const AGENT: Option<$crate::protocol::AgentCapability> = $agent;
        }
    };
}
pub(crate) use request;

/// Declare a domain: the closed set of its requests, in wire order. It
/// states no fact about any of them; each is read from the request's type.
///
/// `domain!(FriendRequest in Friend { List, Accept })` makes the enum, its
/// `name`, `lane`, `class` and `agent_capability`, its `route` to a handler
/// of every request, and `From<each> for IpcRequest`.
macro_rules! domain {
    ($(#[$meta:meta])* $domain:ident in $variant:ident { $($request:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, serde::Serialize, serde::Deserialize)]
        pub enum $domain { $($request($request)),+ }

        impl $domain {
            /// Every request's name, in wire order.
            pub const NAMES: &'static [&'static str] =
                &[$(<$request as $crate::protocol::Request>::NAME),+];

            /// The request's name, without its fields.
            #[must_use]
            pub fn name(&self) -> &'static str {
                self.class().0
            }

            /// The lane the request runs in.
            #[must_use]
            pub fn lane(&self) -> $crate::protocol::Lane {
                self.class().1
            }

            pub(crate) fn class(
                &self,
            ) -> (&'static str, $crate::protocol::Lane, $crate::message::SecurityLevel) {
                match self {
                    $(Self::$request(_) => <$request as $crate::protocol::Request>::class()),+
                }
            }

            /// What an agent needs to send it; `None` when no agent may.
            #[must_use]
            pub fn agent_capability(&self) -> Option<$crate::protocol::AgentCapability> {
                match self {
                    $(Self::$request(_) => <$request as $crate::protocol::Request>::AGENT),+
                }
            }

            /// Answer the request with `handler`, which handles every
            /// request of the domain.
            pub async fn route<H>(self, handler: &H) -> $crate::protocol::IpcResponse
            where
                H: Sync $(+ $crate::protocol::Handle<$request>)+,
            {
                match self {
                    $(Self::$request(request) => $crate::protocol::answer(handler, request).await),+
                }
            }
        }

        impl std::fmt::Debug for $domain {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $(Self::$request(request) => std::fmt::Debug::fmt(request, f)),+
                }
            }
        }

        $(
            impl From<$request> for $domain {
                fn from(request: $request) -> Self {
                    Self::$request(request)
                }
            }

            impl From<$request> for $crate::protocol::IpcRequest {
                fn from(request: $request) -> Self {
                    Self::$variant($domain::$request(request))
                }
            }
        )+
    };
}
pub(crate) use domain;

/// Why [`read`] gave no answer.
#[derive(Debug)]
pub enum NoAnswer {
    /// A refusal, or a review the gate holds.
    Response(Box<IpcResponse>),
    /// A success whose value is not the request's answer: the two ends
    /// were built from different sources.
    Shape,
}
