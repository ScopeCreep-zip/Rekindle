//! `group_dm_ended_admissions` (defect 83, review of #124 S2): the
//! membership generations a group's signed roster replaced for a member.
//! The owner of its behaviour is `rekindle-dm`
//! (`GroupDmDeps::{end_admission, ended_admissions}`); the rows go with
//! their group (`ON DELETE CASCADE`).

use rusqlite::{params, Connection};

/// Record `generation` of `member` in `group_id` as ended.
///
/// # Errors
/// The database refused (no such group among them).
pub fn end(
    conn: &Connection,
    owner_key: &str,
    group_id: &str,
    member: &str,
    generation: &[u8; 16],
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO group_dm_ended_admissions \
         (owner_key, group_id, member, generation) VALUES (?1, ?2, ?3, ?4)",
        params![owner_key, group_id, member, generation.as_slice()],
    )?;
    Ok(())
}

/// Every ended generation of `member` in `group_id`.
///
/// # Errors
/// The database refused, or a stored generation is not 16 bytes.
pub fn of(
    conn: &Connection,
    owner_key: &str,
    group_id: &str,
    member: &str,
) -> rusqlite::Result<Vec<[u8; 16]>> {
    let mut stmt = conn.prepare(
        "SELECT generation FROM group_dm_ended_admissions \
         WHERE owner_key = ?1 AND group_id = ?2 AND member = ?3 ORDER BY generation",
    )?;
    let rows = stmt.query_map(params![owner_key, group_id, member], |row| {
        let bytes: Vec<u8> = row.get(0)?;
        <[u8; 16]>::try_from(bytes.as_slice()).map_err(|_| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Blob,
                "a generation is 16 bytes".into(),
            )
        })
    })?;
    rows.collect()
}

#[cfg(test)]
#[path = "group_dm_ended_admissions_tests.rs"]
mod tests;
