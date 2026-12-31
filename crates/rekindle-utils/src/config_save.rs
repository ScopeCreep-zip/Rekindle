//! Format-preserving writes to the highest-precedence personal configuration layer.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::{Layer, LayerError};
use crate::atomic_file;

/// A preference could not be stored; the caller must retain its proposed edit.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error(transparent)]
    Layers(#[from] LayerError),
    #[error("cannot save configuration: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuration is not valid TOML")]
    Parse(#[from] toml_edit::TomlError),
    #[error("configuration section is not a table")]
    Section,
    #[error("configuration changed while saving; retry the selection")]
    Changed,
}

/// Save one string preference without flattening layers or replacing unrelated values.
///
/// # Errors
/// Layer discovery, parsing or atomic replacement fails, or the file changes during editing.
pub fn save_string(
    explicit: Option<&Path>,
    section: &str,
    key: &str,
    value: &str,
) -> Result<(), SaveError> {
    save_value(explicit, &[section], key, toml_edit::value(value))
}

/// Save a boolean preference with the same layering and durability as strings.
///
/// # Errors
/// As [`save_string`].
pub fn save_bool(
    explicit: Option<&Path>,
    section: &str,
    key: &str,
    value: bool,
) -> Result<(), SaveError> {
    save_value(explicit, &[section], key, toml_edit::value(value))
}

/// Store a validated TUI shortcut, preserving other tables and literal chord keys.
///
/// # Errors
/// As [`save_string`]. The caller validates the table, chord and action before saving.
pub fn save_key_binding(
    explicit: Option<&Path>,
    table: &str,
    chord: &str,
    action: &str,
) -> Result<(), SaveError> {
    save_value(
        explicit,
        &["tui", "keys", table],
        chord,
        toml_edit::value(action),
    )
}

fn save_value(
    explicit: Option<&Path>,
    sections: &[&str],
    key: &str,
    value: toml_edit::Item,
) -> Result<(), SaveError> {
    let layers = super::layers(explicit)?;
    for layer in &layers {
        super::read_layer(layer)?;
    }
    let target = personal_target(&super::personal_layers(explicit)?)?;
    write_path(&target, sections, key, value)
}

fn personal_target(layers: &[Layer]) -> Result<PathBuf, SaveError> {
    let mut target = None;
    // System configuration is never a write target. The last personal layer wins even
    // when it currently omits this preference, matching load_layers' key precedence.
    for layer in layers {
        super::read_layer(layer)?;
        match layer {
            Layer::File(path) | Layer::Required(path) => target = Some(path.clone()),
            Layer::DropIns(dir) => {
                let entries = match std::fs::read_dir(dir) {
                    Ok(entries) => entries,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                };
                let mut paths = Vec::new();
                for entry in entries {
                    let path = entry?.path();
                    if path
                        .extension()
                        .is_some_and(|extension| extension == "toml")
                    {
                        paths.push(path);
                    }
                }
                if let Some(path) = paths.into_iter().max() {
                    target = Some(path);
                }
            }
        }
    }
    target.ok_or_else(|| LayerError::NoDir("personal").into())
}

fn contents(path: &Path) -> Result<Option<String>, std::io::Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_path(
    path: &Path,
    sections: &[&str],
    key: &str,
    mut replacement: toml_edit::Item,
) -> Result<(), SaveError> {
    // Resolve links so a managed configuration link is not silently replaced.
    let path: PathBuf = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => std::fs::canonicalize(path)?,
        Ok(_) => path.to_owned(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => path.to_owned(),
        Err(error) => return Err(error.into()),
    };
    let before = contents(&path)?;
    let mut document = before
        .as_deref()
        .unwrap_or_default()
        .parse::<toml_edit::DocumentMut>()?;
    let mut table: &mut dyn toml_edit::TableLike = document.as_table_mut();
    for section in sections {
        if !table.contains_key(section) {
            table.insert(section, toml_edit::table());
        }
        table = table
            .get_mut(section)
            .and_then(toml_edit::Item::as_table_like_mut)
            .ok_or(SaveError::Section)?;
    }
    if let (Some(old), Some(new)) = (
        table.get(key).and_then(toml_edit::Item::as_value),
        replacement.as_value_mut(),
    ) {
        *new.decor_mut() = old.decor().clone();
    }
    table.insert(key, replacement);
    let parent = atomic_file::directory(&path);
    std::fs::create_dir_all(parent)?;
    // A name of its own, unlike `atomic_file::replace`: any frontend may save
    // at the same moment, and one must not take the other's partial file.
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    if before.is_some() {
        let permissions = std::fs::metadata(&path)?.permissions();
        if permissions.readonly() {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        }
        temporary.as_file().set_permissions(permissions)?;
    }
    temporary.write_all(document.to_string().as_bytes())?;
    temporary.as_file().sync_all()?;
    persist_unchanged(temporary, &path, before.as_deref())?;
    atomic_file::settle(&path)?;
    Ok(())
}

/// An edit discovered before replacement must not be overwritten by the proposed value.
fn persist_unchanged(
    temporary: tempfile::NamedTempFile,
    path: &Path,
    before: Option<&str>,
) -> Result<(), SaveError> {
    if contents(path)?.as_deref() != before {
        return Err(SaveError::Changed);
    }
    if before.is_some() && std::fs::metadata(path)?.permissions().readonly() {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
    }
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
#[path = "config_save_tests.rs"]
mod tests;
