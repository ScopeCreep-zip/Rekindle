//! `check-intent-table` (rule B23, plan U1.2): every Tauri command
//! registered in `src-tauri/src/invoke.rs` (its domain macros) and every `IpcRequest` variant
//! is classified in `rekindle_types::intent::COMMAND_TABLE`, and the table
//! names nothing that does not exist. A new command does not ship until it
//! is an intent of some class or listed as not one, so no frontend can
//! carry an unclassified action past the gate.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{anyhow, Context, Result};

const INVOKE: &str = "src-tauri/src/invoke.rs";
const IPC_PROTOCOL: &str = "crates/rekindle-ipc/src/protocol/mod.rs";
/// Each domain's file: an `IpcRequest` variant that carries one type stands
/// for every request that type declares, and the type is found here by its
/// name. No list of domains is kept: `IpcRequest` is the list.
const IPC_DOMAINS: &str = "crates/rekindle-ipc/src/protocol";
const IPC_COMMUNITY: &str = "crates/rekindle-ipc/src/protocol/community";
/// The one variant whose type carries domain enums of its own.
const COMMUNITY: &str = "Community";
const TABLE: &str = "crates/rekindle-types/src/intent/table";

/// The command names in `invoke.rs`'s domain lists.
fn tauri_commands(src: &str) -> Vec<String> {
    src.split("commands::")
        .skip(1)
        .filter_map(|rest| {
            let path: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
                .collect();
            path.rsplit("::").next().map(str::to_string)
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// `pub enum {name}` in `file`.
fn enum_named<'a>(file: &'a syn::File, name: &str) -> Option<&'a syn::ItemEnum> {
    file.items.iter().find_map(|item| match item {
        syn::Item::Enum(e) if e.ident == name => Some(e),
        _ => None,
    })
}

/// The type a variant carries, when it carries exactly one.
fn carried_type(variant: &syn::Variant) -> Option<String> {
    match &variant.fields {
        syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => match &fields.unnamed[0].ty {
            syn::Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
            _ => None,
        },
        _ => None,
    }
}

/// The tokens of each `{name}! { … }` item in `file`, without the
/// attributes (doc comments included) they begin with.
fn macro_bodies(file: &syn::File, name: &str) -> Vec<Vec<proc_macro2::TokenTree>> {
    use proc_macro2::TokenTree;
    file.items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Macro(m) if m.mac.path.is_ident(name) => Some(&m.mac.tokens),
            _ => None,
        })
        .map(|tokens| {
            let mut body = Vec::new();
            let mut trees = tokens.clone().into_iter();
            while let Some(tree) = trees.next() {
                let attribute =
                    body.is_empty() && matches!(&tree, TokenTree::Punct(p) if p.as_char() == '#');
                if attribute {
                    // The `[…]` of `#[…]`.
                    trees.next();
                } else {
                    body.push(tree);
                }
            }
            body
        })
        .collect()
}

/// The request types `domain! { {name} in Variant { A, B } }` lists in
/// `file`, in wire order.
fn domain_requests(file: &syn::File, name: &str) -> Option<Vec<String>> {
    use proc_macro2::TokenTree;
    macro_bodies(file, "domain").into_iter().find_map(|body| {
        let declares = matches!(body.first(), Some(TokenTree::Ident(i)) if i == name);
        let listed = body.iter().find_map(|tree| match tree {
            TokenTree::Group(group) => Some(group.stream()),
            _ => None,
        })?;
        declares.then(|| {
            listed
                .into_iter()
                .filter_map(|tree| match tree {
                    TokenTree::Ident(request) => Some(request.to_string()),
                    _ => None,
                })
                .collect()
        })
    })
}

/// The wire name `request! { Name { … }, "WireName", … }` states for
/// `request` in `file`: the first string after the type. `request!` is the
/// one way a request is declared, so a type declared any other way has no
/// name here and fails the gate.
fn request_name(file: &syn::File, request: &str) -> Option<String> {
    use proc_macro2::{TokenStream, TokenTree};
    macro_bodies(file, "request").into_iter().find_map(|body| {
        let declares = matches!(body.first(), Some(TokenTree::Ident(i)) if i == request);
        let wire = body.into_iter().find_map(|tree| match tree {
            TokenTree::Literal(literal) => {
                syn::parse2::<syn::LitStr>(TokenStream::from(TokenTree::Literal(literal))).ok()
            }
            _ => None,
        })?;
        declares.then(|| wire.value())
    })
}

/// A variant's wire name: its `#[serde(rename = "…")]`, else its ident.
fn wire_name(variant: &syn::Variant) -> Result<String> {
    let mut name = variant.ident.to_string();
    for attr in variant.attrs.iter().filter(|a| a.path().is_ident("serde")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename") {
                name = meta.value()?.parse::<syn::LitStr>()?.value();
            } else if meta.input.peek(syn::Token![=]) {
                meta.value()?.parse::<syn::Expr>()?;
            }
            Ok(())
        })
        .with_context(|| format!("reading the serde attribute of `{}`", variant.ident))?;
    }
    Ok(name)
}

/// The leaf names the domain type `name` declares, which
/// `IpcRequest::name` answers (`TransferList`, `LobbyHost`, …). A domain is
/// declared in one of `domains` (path, source) in one of two forms: an enum
/// whose variants are named on the wire by `#[serde(rename)]`, or
/// `domain!` over types that `request!` names.
fn domain_leaves(name: &str, domains: &[(String, String)]) -> Result<Vec<String>> {
    for (path, src) in domains {
        let file = syn::parse_file(src).with_context(|| format!("parsing {path}"))?;
        if let Some(e) = enum_named(&file, name) {
            return e.variants.iter().map(wire_name).collect();
        }
        if let Some(requests) = domain_requests(&file, name) {
            return requests
                .iter()
                .map(|request| {
                    request_name(&file, request).ok_or_else(|| {
                        anyhow!(
                            "`{name}` lists `{request}`, which no `request!` in {path} declares"
                        )
                    })
                })
                .collect();
        }
    }
    Err(anyhow!(
        "no `enum {name}` and no `domain! {{ {name} … }}` in {IPC_DOMAINS}"
    ))
}

/// The leaf names of `pub enum IpcRequest`. A variant that carries one type
/// stands for every request of that type: `Community` for every leaf of
/// every domain enum `CommunityRequest` carries (`community` is each file
/// of `IPC_COMMUNITY`), any other for the leaves its domain declares in
/// one of `domains`. Every other variant is a request itself.
fn ipc_requests(
    protocol: &str,
    community: &[String],
    domains: &[(String, String)],
) -> Result<Vec<String>> {
    let protocol = syn::parse_file(protocol).with_context(|| format!("parsing {IPC_PROTOCOL}"))?;
    let top = enum_named(&protocol, "IpcRequest")
        .ok_or_else(|| anyhow!("no `enum IpcRequest` in {IPC_PROTOCOL}"))?;
    if !top.variants.iter().any(|v| v.ident == COMMUNITY) {
        return Err(anyhow!("no `IpcRequest::{COMMUNITY}` in {IPC_PROTOCOL}"));
    }
    let mut enums = Vec::new();
    for src in community {
        let file = syn::parse_file(src).with_context(|| format!("parsing {IPC_COMMUNITY}"))?;
        enums.extend(file.items.into_iter().filter_map(|item| match item {
            syn::Item::Enum(e) => Some(e),
            _ => None,
        }));
    }
    let find = |name: &str| {
        enums
            .iter()
            .find(|e| e.ident == name)
            .ok_or_else(|| anyhow!("no `enum {name}` in {IPC_COMMUNITY}"))
    };
    let mut nested = Vec::new();
    for domain in &find("CommunityRequest")?.variants {
        let sub = carried_type(domain).ok_or_else(|| {
            anyhow!(
                "`CommunityRequest::{}` does not carry one domain enum",
                domain.ident
            )
        })?;
        nested.extend(find(&sub)?.variants.iter().map(|v| v.ident.to_string()));
    }
    let mut own = Vec::new();
    for variant in top.variants.iter().filter(|v| v.ident != COMMUNITY) {
        match carried_type(variant) {
            Some(domain) => nested.extend(domain_leaves(&domain, domains)?),
            None => own.push(variant.ident.to_string()),
        }
    }
    Ok(own.into_iter().chain(nested).collect())
}

/// Every `.rs` file directly in `dir` (a path under the root), in name
/// order: its path and its source.
fn sources(root: &Path, dir: &str) -> Result<Vec<(String, String)>> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(root.join(dir)).with_context(|| format!("reading {dir}"))? {
        let path = entry.with_context(|| format!("reading {dir}"))?.path();
        if path.extension().is_some_and(|x| x == "rs") {
            paths.push(path);
        }
    }
    paths.sort();
    paths
        .iter()
        .map(|p| {
            let src =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            Ok((p.display().to_string(), src))
        })
        .collect()
}

/// The first element of every `(name, kind)` row of one part of
/// `COMMAND_TABLE`: each `const …_ROWS: &[…] = &[…]` in a file of `intent/table/`.
fn table_names(src: &str) -> Result<Vec<String>> {
    let file = syn::parse_file(src).context("parsing the intent table")?;
    let mut names = Vec::new();
    for part in file.items.iter().filter_map(|item| match item {
        syn::Item::Const(c) if c.ident.to_string().ends_with("_ROWS") => Some(c),
        _ => None,
    }) {
        let syn::Expr::Reference(reference) = &*part.expr else {
            return Err(anyhow!("{} is not `&[…]`", part.ident));
        };
        let syn::Expr::Array(rows) = &*reference.expr else {
            return Err(anyhow!("{} is not `&[…]`", part.ident));
        };
        for row in &rows.elems {
            let syn::Expr::Tuple(t) = row else {
                return Err(anyhow!("a {} row is not a tuple", part.ident));
            };
            let Some(syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            })) = t.elems.first()
            else {
                return Err(anyhow!("a {} row does not start with a name", part.ident));
            };
            names.push(s.value());
        }
    }
    Ok(names)
}

/// The names of every part of the table, the files read in name order.
fn table_parts(root: &Path) -> Result<Vec<String>> {
    let dir = root.join(TABLE);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .with_context(|| format!("listing {TABLE}"))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<_>>()
        .with_context(|| format!("listing {TABLE}"))?;
    files.retain(|p| p.extension().is_some_and(|x| x == "rs"));
    files.sort();
    let mut names = Vec::new();
    for path in files {
        let src = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        names.extend(table_names(&src)?);
    }
    if names.is_empty() {
        return Err(anyhow!("no `const …_ROWS` table part in {TABLE}"));
    }
    Ok(names)
}

/// Every mismatch between the code's names and the table's.
fn compare(commands: &[String], requests: &[String], table: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for name in table {
        if !seen.insert(name.as_str()) {
            problems.push(format!("`{name}` is listed twice in {TABLE}"));
        }
    }
    let code: BTreeSet<&str> = commands
        .iter()
        .chain(requests)
        .map(String::as_str)
        .collect();
    for name in &code {
        if !seen.contains(name) {
            problems.push(format!(
                "`{name}` is not classified in {TABLE} (an IntentKind, or None for a read)"
            ));
        }
    }
    for name in &seen {
        if !code.contains(name) {
            problems.push(format!(
                "{TABLE} lists `{name}`, which is neither a registered command nor an IpcRequest"
            ));
        }
    }
    problems
}

pub(crate) fn check_intent_table(root: &Path) -> Result<()> {
    let read = |rel: &str| {
        std::fs::read_to_string(root.join(rel)).with_context(|| format!("reading {rel}"))
    };
    let community: Vec<String> = sources(root, IPC_COMMUNITY)?
        .into_iter()
        .map(|(_, src)| src)
        .collect();
    let problems = compare(
        &tauri_commands(&read(INVOKE)?),
        &ipc_requests(
            &read(IPC_PROTOCOL)?,
            &community,
            &sources(root, IPC_DOMAINS)?,
        )?,
        &table_parts(root)?,
    );
    if problems.is_empty() {
        return Ok(());
    }
    for p in &problems {
        eprintln!("  ✗ {p}");
    }
    Err(anyhow!(
        "{} intent-table problem(s); classify per realignment/r9-intents.md §7.2",
        problems.len()
    ))
}

#[cfg(test)]
#[path = "intent_table_tests.rs"]
mod tests;
