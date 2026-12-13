//! Guard the native signal boundary even when the desktop is built on macOS
//! or Windows. Follow local free functions from GTK callbacks and require
//! other synchronous calls to be known GTK or local-state operations.

use std::path::Path;

use anyhow::{bail, Context, Result};
use syn::visit::{self, Visit};
use syn::{Expr, ExprCall, ExprMethodCall, File, Item, Macro};

use crate::walk_source_files;

struct SignalCalls<'a> {
    file: &'a File,
    helpers: Vec<String>,
    violations: Vec<String>,
}

impl<'ast> Visit<'ast> for SignalCalls<'ast> {
    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let parts: Vec<_> = path
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            let name = parts.join("::");
            if name == "glib::idle_add_local_once" {
                for arg in &call.args {
                    if !matches!(arg, Expr::Closure(_)) {
                        self.visit_expr(arg);
                    }
                }
                return;
            }
            match name.as_str() {
                "Rc::clone" | "Rc::as_ptr" | "Weak::as_ptr" | "std::ptr::eq"
                | "WidgetExt::hide" | "WidgetExt::window" => {}
                _ => {
                    let helper = self.file.items.iter().find_map(|item| match item {
                        Item::Fn(f) if f.sig.ident == name => Some(f),
                        _ => None,
                    });
                    if let Some(helper) = helper {
                        if !self.helpers.contains(&name) {
                            self.helpers.push(name);
                            self.visit_block(&helper.block);
                            self.helpers.pop();
                        }
                    } else {
                        self.violations.push(name);
                    }
                }
            }
            for arg in &call.args {
                self.visit_expr(arg);
            }
        } else {
            self.violations.push("indirect call".into());
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        let name = call.method.to_string();
        if !matches!(
            name.as_str(),
            "and_then"
                | "announce_csd"
                | "borrow_mut"
                | "clone"
                | "downcast"
                | "get"
                | "is_some_and"
                | "ok"
                | "remove"
                | "replace"
                | "set"
                | "upgrade"
                | "with"
        ) {
            self.violations.push(name);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if let Some(name) = mac.path.segments.last() {
            self.violations.push(format!("macro {}!", name.ident));
        }
    }
}

struct Signals<'a> {
    calls: SignalCalls<'a>,
}

impl<'ast> Visit<'ast> for Signals<'ast> {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method.to_string().starts_with("connect_") {
            for arg in &call.args {
                if matches!(arg, Expr::Closure(_)) {
                    self.calls.visit_expr(arg);
                } else {
                    self.calls
                        .violations
                        .push(format!("{} expects an inline callback", call.method));
                }
            }
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn scan(file: &File) -> Vec<String> {
    let mut signals = Signals {
        calls: SignalCalls {
            file,
            helpers: Vec::new(),
            violations: Vec::new(),
        },
    };
    signals.visit_file(file);
    signals.calls.violations
}

pub(crate) fn check(root: &Path) -> Result<()> {
    let mut violations = Vec::new();
    for path in walk_source_files(&root.join("src-tauri/src/windows"), &["rs"])? {
        let source = std::fs::read_to_string(&path)?;
        let file =
            syn::parse_file(&source).with_context(|| format!("parsing {}", path.display()))?;
        for name in scan(&file) {
            violations.push(format!("{}: {name}", path.display()));
        }
    }
    if !violations.is_empty() {
        bail!(
            "Calls in GTK signals must stay native; defer Tauri and Host work to GLib idle:\n{}",
            violations.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "gtk_signals_tests.rs"]
mod tests;
