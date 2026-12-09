//! Recover caller-owned routes before attach, using the same node-local
//! TableStore as Veilid's route store.

use veilid_core::{RouteId, TableDB, VeilidAPI, VeilidAPIError, VeilidAPIResult};

use crate::error::ProtocolError;

const OWN_ROUTES_TABLE: &str = "rekindle_own_routes";
const ROUTE_ID_COLUMN: u32 = 0;

pub(crate) async fn open(api: &VeilidAPI) -> VeilidAPIResult<TableDB> {
    api.open_table_db(OWN_ROUTES_TABLE, 1).await
}

pub(crate) async fn record(table: &TableDB, id: &RouteId) -> VeilidAPIResult<()> {
    table
        .store(
            ROUTE_ID_COLUMN,
            id.to_string().into_bytes().into(),
            Vec::new().into(),
        )
        .await
}

pub(crate) async fn recover(
    api: &VeilidAPI,
    mut release: impl FnMut(&VeilidAPI, RouteId) -> VeilidAPIResult<()>,
) -> Result<(), ProtocolError> {
    let table = open(api)
        .await
        .map_err(|_| ProtocolError::OwnRouteRecovery("could not open the route registry"))?;
    let keys = table
        .get_keys(ROUTE_ID_COLUMN)
        .await
        .map_err(|_| ProtocolError::OwnRouteRecovery("could not read the route registry"))?;
    let recorded = keys.len();
    let mut released = 0_usize;
    let mut forgotten = 0_usize;
    for key in keys {
        let id = std::str::from_utf8(&key)
            .ok()
            .and_then(|text| text.parse().ok())
            .ok_or(ProtocolError::OwnRouteRecovery(
                "invalid route registry entry",
            ))?;
        match release(api, id) {
            // The removal is only in memory until Veilid saves. Keep the row
            // so another startup can release the route again after a crash.
            Ok(()) => released = released.saturating_add(1),
            Err(VeilidAPIError::InvalidArgument { .. }) => {
                forgotten = forgotten.saturating_add(1);
                table.delete(ROUTE_ID_COLUMN, key).await.map_err(|_| {
                    ProtocolError::OwnRouteRecovery("could not remove an obsolete registry entry")
                })?;
            }
            Err(_) => return Err(ProtocolError::OwnRouteRecovery("could not release a route")),
        }
    }
    // Counts only: a route id is never logged.
    tracing::debug!(
        recorded,
        released,
        forgotten,
        "own routes from the last run recovered before attach"
    );
    Ok(())
}

#[cfg(test)]
#[path = "own_route_registry_tests.rs"]
mod tests;
