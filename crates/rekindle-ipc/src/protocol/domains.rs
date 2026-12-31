//! The domains of [`super::IpcRequest`], once: what a request is called, the
//! lane it runs in, who may send it and how a log shows it are each read
//! from the domain that holds it.

/// Match an `IpcRequest`: `$told` of whichever domain's request `$held` is,
/// and `$own` for the requests of the gate and the bus, which stand alone.
macro_rules! of_domain {
    ($request:expr, $held:ident => $told:expr, { $($own:tt)+ }) => {
        match $request {
            $crate::protocol::IpcRequest::Identity($held) => $told,
            $crate::protocol::IpcRequest::Factor($held) => $told,
            $crate::protocol::IpcRequest::Node($held) => $told,
            $crate::protocol::IpcRequest::QuickWipe($held) => $told,
            $crate::protocol::IpcRequest::Friend($held) => $told,
            $crate::protocol::IpcRequest::Community($held) => $told,
            $crate::protocol::IpcRequest::Transfer($held) => $told,
            $crate::protocol::IpcRequest::Dm($held) => $told,
            $crate::protocol::IpcRequest::Reading($held) => $told,
            $crate::protocol::IpcRequest::Following($held) => $told,
            $crate::protocol::IpcRequest::Draft($held) => $told,
            $crate::protocol::IpcRequest::Workspace($held) => $told,
            $crate::protocol::IpcRequest::Outbox($held) => $told,
            $crate::protocol::IpcRequest::GroupDm($held) => $told,
            $crate::protocol::IpcRequest::Lobby($held) => $told,
            $crate::protocol::IpcRequest::Disappearing($held) => $told,
            $crate::protocol::IpcRequest::Presence($held) => $told,
            $crate::protocol::IpcRequest::Profile($held) => $told,
            $crate::protocol::IpcRequest::Preferences($held) => $told,
            $crate::protocol::IpcRequest::Game($held) => $told,
            $crate::protocol::IpcRequest::Servers($held) => $told,
            $crate::protocol::IpcRequest::Skin($held) => $told,
            $crate::protocol::IpcRequest::Voice($held) => $told,
            $crate::protocol::IpcRequest::GroupCall($held) => $told,
            $crate::protocol::IpcRequest::Host($held) => $told,
            $($own)+
        }
    };
}
pub(super) use of_domain;
