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
/// The one variant whose type carries domains of its own.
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

/// The domain types `community_domains! { Variant(Type), … }` lists in
/// `file`: what `CommunityRequest` carries.
fn community_domains(file: &syn::File) -> Option<Vec<String>> {
    use proc_macro2::{Delimiter, TokenTree};
    let body = macro_bodies(file, "community_domains").into_iter().next()?;
    Some(
        body.into_iter()
            .filter_map(|tree| match tree {
                TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis => {
                    Some(group.stream().to_string())
                }
                _ => None,
            })
            .collect(),
    )
}

/// The leaf names the domain type `name` declares, which
/// `IpcRequest::name` answers (`TransferList`, `ChannelCreate`, …):
/// `domain!` lists its requests, and `request!` in the same file names each.
fn domain_leaves(name: &str, domains: &[(String, syn::File)]) -> Result<Vec<String>> {
    for (path, file) in domains {
        let Some(requests) = domain_requests(file, name) else {
            continue;
        };
        return requests
            .iter()
            .map(|request| {
                request_name(file, request).ok_or_else(|| {
                    anyhow!("`{name}` lists `{request}`, which no `request!` in {path} declares")
                })
            })
            .collect();
    }
    Err(anyhow!(
        "no `domain! {{ {name} … }}` in {IPC_DOMAINS} or {IPC_COMMUNITY}"
    ))
}

/// The leaf names of `pub enum IpcRequest`. A variant that carries one type
/// stands for every request of that domain, `Community` for those of every
/// domain `CommunityRequest` carries. Every other variant is a request
/// itself. `domains` is each file (path, source) that may declare one.
fn ipc_requests(protocol: &str, domains: &[(String, String)]) -> Result<Vec<String>> {
    let protocol = syn::parse_file(protocol).with_context(|| format!("parsing {IPC_PROTOCOL}"))?;
    let top = enum_named(&protocol, "IpcRequest")
        .ok_or_else(|| anyhow!("no `enum IpcRequest` in {IPC_PROTOCOL}"))?;
    if !top.variants.iter().any(|v| v.ident == COMMUNITY) {
        return Err(anyhow!("no `IpcRequest::{COMMUNITY}` in {IPC_PROTOCOL}"));
    }
    let domains: Vec<(String, syn::File)> = domains
        .iter()
        .map(|(path, src)| {
            let file = syn::parse_file(src).with_context(|| format!("parsing {path}"))?;
            Ok((path.clone(), file))
        })
        .collect::<Result<_>>()?;
    let community = domains
        .iter()
        .find_map(|(_, file)| community_domains(file))
        .filter(|listed| !listed.is_empty())
        .ok_or_else(|| anyhow!("no `community_domains! {{ … }}` in {IPC_COMMUNITY}"))?;
    let mut requests = Vec::new();
    for variant in &top.variants {
        match carried_type(variant) {
            Some(_) if variant.ident == COMMUNITY => {
                for domain in &community {
                    requests.extend(domain_leaves(domain, &domains)?);
                }
            }
            Some(domain) => requests.extend(domain_leaves(&domain, &domains)?),
            None => requests.push(variant.ident.to_string()),
        }
    }
    Ok(requests)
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
    let mut domains = sources(root, IPC_DOMAINS)?;
    domains.extend(sources(root, IPC_COMMUNITY)?);
    let problems = compare(
        &tauri_commands(&read(INVOKE)?),
        &ipc_requests(&read(IPC_PROTOCOL)?, &domains)?,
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
