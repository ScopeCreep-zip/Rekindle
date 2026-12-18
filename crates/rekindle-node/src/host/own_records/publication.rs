//! Route and profile fields published while holding our own records.

use rekindle_protocol::dht::{mailbox, profile};
use rekindle_records::port::{RecordPort, RouteClass};
use rekindle_transport::route_trace;

use super::super::own_records_landed;
use super::{OwnRecordKeys, OwnRecords};

impl OwnRecords {
    pub(super) async fn finish_contact_publication(
        &self,
        pool: &dyn RecordPort,
        keys: &OwnRecordKeys,
        route_blob: &[u8],
        device_list: &[u8],
        profile_landed: Option<bool>,
        mailbox_landed: Option<bool>,
    ) {
        let mailbox_route = async {
            match (mailbox_landed, &keys.mailbox) {
                (Some(landed), _) => landed,
                (None, Some(key)) => self.publish_mailbox_route(pool, key, route_blob).await,
                (None, None) => false,
            }
        };
        let new_profile_fields = async {
            match (profile_landed, &keys.profile) {
                (Some(landed), _) => landed,
                (None, Some(key)) => self.publish_new_profile_fields(pool, key, route_blob).await,
                (None, None) => false,
            }
        };
        let device_list = async {
            if let Some(key) = &keys.profile {
                self.device_list(pool, key, device_list).await;
            }
        };
        let (mailbox_landed, profile_landed, ()) =
            tokio::join!(mailbox_route, new_profile_fields, device_list);
        let routes = self.transport.routes();
        let route_id = route_trace::own_route_id(routes.as_ref(), RouteClass::General, route_blob);
        route_trace::published(
            RouteClass::General,
            route_id.as_deref(),
            route_blob,
            profile_landed && mailbox_landed,
        );
    }

    async fn publish_new_profile_fields(
        &self,
        pool: &dyn RecordPort,
        key: &str,
        route_blob: &[u8],
    ) -> bool {
        let status = self.presence.view().status_message;
        let ready = own_records_landed::write_started(&self.transport, "profile fields");
        let route = profile::set_own_profile_subkey(
            pool,
            key,
            profile::SUBKEY_ROUTE_BLOB,
            route_blob.to_vec(),
        );
        let status = profile::set_own_profile_subkey(
            pool,
            key,
            profile::SUBKEY_STATUS_MESSAGE,
            status.into_bytes(),
        );
        let (route, status) = tokio::join!(route, status);
        own_records_landed::write_ended(ready, "profile route", route.as_ref().ok());
        own_records_landed::write_ended(ready, "profile status", status.as_ref().ok());
        let route_landed = route.as_ref().is_ok_and(|outcome| !outcome.missed());
        if !route_landed || !status.as_ref().is_ok_and(|outcome| !outcome.missed()) {
            tracing::warn!(
                ?route,
                ?status,
                "own records: new profile fields not all stored"
            );
        }
        route_landed
    }

    pub(super) async fn hold_mailbox(
        &self,
        pool: &dyn RecordPort,
        existing: Option<String>,
        identity_keypair: &str,
    ) -> Option<String> {
        let key = if let Some(key) = existing {
            if let Err(e) = mailbox::open_mailbox_writable(pool, &key, identity_keypair).await {
                tracing::warn!(error = %e, "own records: mailbox not reopened");
                return None;
            }
            key
        } else {
            let (_, key) = mailbox::create_mailbox(pool, identity_keypair)
                .await
                .map_err(|e| tracing::warn!(error = %e, "own records: mailbox not created"))
                .ok()?;
            let db = self.db.current().ok()?;
            let (pk, k) = (self.public_key.clone(), key.clone());
            if let Err(e) = db
                .call(move |conn| rekindle_db::repo::identity::set_mailbox_key(conn, &pk, &k))
                .await
            {
                tracing::error!(error = %e, "own records: mailbox key not saved");
            }
            key
        };
        Some(key)
    }

    pub(super) async fn publish_mailbox_route(
        &self,
        pool: &dyn RecordPort,
        key: &str,
        route_blob: &[u8],
    ) -> bool {
        let ready = own_records_landed::write_started(&self.transport, "mailbox route");
        let written = mailbox::update_mailbox_route(pool, key, route_blob).await;
        own_records_landed::write_ended(ready, "mailbox route", written.as_ref().ok());
        match written {
            Ok(outcome) if !outcome.missed() => true,
            Ok(outcome) => {
                tracing::warn!(
                    ?outcome,
                    "own records: mailbox route not stored at consensus"
                );
                false
            }
            Err(e) => {
                tracing::warn!(error = %e, "own records: mailbox route not written");
                false
            }
        }
    }
}
