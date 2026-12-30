//! What this terminal can do, each fact with where it came from. Decided
//! once from the environment and the terminal's answers, as a pure function
//! of both, and believed from then on.

use crate::tokens::Depth;

use super::ask::Answered;

/// What the process was started with: nothing here reads the environment
/// itself, so every branch is a test with a struct filled by hand.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Env {
    /// Whether output is a terminal.
    pub terminal: bool,
    pub vars: Vec<(String, String)>,
}

impl Env {
    /// The process's own.
    pub fn of_process(terminal: bool) -> Self {
        Self {
            terminal,
            vars: std::env::vars().collect(),
        }
    }

    /// A variable that is set and not empty.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars
            .iter()
            .find(|(key, value)| key == name && !value.is_empty())
            .map(|(_, value)| value.as_str())
    }
}

/// Where a fact came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    /// The terminal said so, in answer to the named question.
    Reply(&'static str),
    /// A variable of the environment, with its value.
    Env(&'static str, String),
    /// Nothing said otherwise.
    Default,
}

/// A fact and its evidence, or the plain statement that it is not known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known<T> {
    Yes(T, Evidence),
    Unknown,
}

impl<T: Copy> Known<T> {
    pub const fn value(&self) -> Option<T> {
        match self {
            Self::Yes(value, _) => Some(*value),
            Self::Unknown => None,
        }
    }
}

/// A program between this one and the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Multiplexer {
    Tmux,
    Tuios,
    Zellij,
    Screen,
}

/// The table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caps {
    pub depth: Known<Depth>,
    /// The terminal's own text colour and ground.
    pub colours: Known<([u8; 3], [u8; 3])>,
    pub keyboard: Known<bool>,
    pub sync: Known<bool>,
    /// Whether the terminal reports a change of its colours by itself.
    pub colour_reports: Known<bool>,
    pub clipboard: Known<bool>,
    pub cell_pixels: Known<(u16, u16)>,
    pub unicode: Known<bool>,
    pub multiplexer: Option<(Multiplexer, Evidence)>,
    /// The terminal's own name, as it gave it. Shown on the doctor page and
    /// nowhere else.
    pub version: Option<String>,
}

/// The multiplexer the environment names. The innermost is the one that
/// matters, and each sets its own variable.
pub fn multiplexer(env: &Env) -> Option<(Multiplexer, Evidence)> {
    let named = |name: &'static str, kind| {
        env.var(name)
            .map(|value| (kind, Evidence::Env(name, value.to_owned())))
    };
    named("TUIOS_SESSION", Multiplexer::Tuios)
        .or_else(|| named("ZELLIJ", Multiplexer::Zellij))
        .or_else(|| named("TMUX", Multiplexer::Tmux))
        .or_else(|| named("STY", Multiplexer::Screen))
}

/// Whether the terminal is asked anything. Nothing is written where it
/// would be shown as text or would never be answered.
pub fn asked(env: &Env) -> bool {
    env.terminal
        && env
            .var("TERM")
            .is_some_and(|term| term != "dumb" && !term.starts_with("Eterm"))
        && !matches!(multiplexer(env), Some((Multiplexer::Screen, _)))
}

/// What `FORCE_COLOR` and `CLICOLOR_FORCE` demand.
fn forced(env: &Env) -> Option<(Depth, Evidence)> {
    if let Some(level) = env.var("FORCE_COLOR") {
        let depth = match level {
            "0" | "false" => Depth::NoColour,
            "2" => Depth::Ansi256,
            "3" => Depth::TrueColour,
            _ => Depth::Ansi16,
        };
        return Some((depth, Evidence::Env("FORCE_COLOR", level.to_owned())));
    }
    env.var("CLICOLOR_FORCE")
        .filter(|value| *value != "0")
        .map(|value| {
            (
                Depth::Ansi16,
                Evidence::Env("CLICOLOR_FORCE", value.to_owned()),
            )
        })
}

/// The depth, by a written order: not a terminal; `NO_COLOR`; a forced
/// level; the terminal's own answer; the environment. Through a multiplexer
/// `COLORTERM` describes the terminal outside and is not believed.
pub fn depth(env: &Env, answer: &Answered) -> (Depth, Evidence) {
    if !env.terminal {
        return (Depth::NoTty, Evidence::Default);
    }
    if let Some(value) = env.var("NO_COLOR") {
        return (Depth::NoColour, Evidence::Env("NO_COLOR", value.to_owned()));
    }
    if let Some(forced) = forced(env) {
        return forced;
    }
    if answer.rgb {
        return (Depth::TrueColour, Evidence::Reply("the 24-bit probe"));
    }
    let through = multiplexer(env).is_some();
    let from_env = Depth::from_env(
        |name| {
            (!(through && name == "COLORTERM"))
                .then(|| env.var(name).map(str::to_owned))
                .flatten()
        },
        true,
    );
    // Apple's terminal names 256 colours and mangles 24-bit ones.
    let capped = match env.var("TERM_PROGRAM") {
        Some("Apple_Terminal") => from_env.min(Depth::Ansi256),
        _ => from_env,
    };
    let evidence = match (env.var("COLORTERM"), env.var("TERM")) {
        (Some(value), _) if !through && capped == Depth::TrueColour => {
            Evidence::Env("COLORTERM", value.to_owned())
        }
        (_, Some(term)) => Evidence::Env("TERM", term.to_owned()),
        (_, None) => Evidence::Default,
    };
    (capped, evidence)
}

/// Whether the locale says text is UTF-8, by the order the C library reads
/// its variables.
fn unicode(env: &Env) -> Known<bool> {
    for name in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Some(value) = env.var(name) {
            let lower = value.to_ascii_lowercase();
            let utf8 = lower.contains("utf-8") || lower.contains("utf8");
            return Known::Yes(utf8, Evidence::Env(name, value.to_owned()));
        }
    }
    Known::Unknown
}

impl Caps {
    /// The table for `env` and what the terminal answered.
    pub fn decide(env: &Env, answer: &Answered) -> Self {
        let (depth, evidence) = depth(env, answer);
        // Silence after the fence is "no"; silence with no fence is unknown.
        let said = |yes: bool, question: &'static str| match (yes, answer.fenced) {
            (true, _) => Known::Yes(true, Evidence::Reply(question)),
            (false, true) => Known::Yes(false, Evidence::Reply("device attributes, and no more")),
            (false, false) => Known::Unknown,
        };
        Self {
            depth: Known::Yes(depth, evidence),
            colours: match (answer.foreground, answer.background) {
                (Some(text), Some(ground)) => {
                    Known::Yes((text, ground), Evidence::Reply("OSC 10 and 11"))
                }
                _ => Known::Unknown,
            },
            // VS Code's terminal under WSL says yes and then loses keys.
            keyboard: match (env.var("WSL_DISTRO_NAME"), env.var("TERM_PROGRAM")) {
                (Some(_), Some("vscode")) => {
                    Known::Yes(false, Evidence::Env("TERM_PROGRAM", "vscode".to_owned()))
                }
                _ => said(answer.keyboard, "the keyboard protocol query"),
            },
            sync: said(answer.sync, "DECRQM 2026"),
            colour_reports: said(answer.colour_reports, "DECRQM 2031"),
            // No terminal says whether it honours OSC 52.
            clipboard: Known::Unknown,
            cell_pixels: answer.cell_pixels.map_or(Known::Unknown, |cell| {
                Known::Yes(cell, Evidence::Reply("the cell size report"))
            }),
            unicode: unicode(env),
            multiplexer: multiplexer(env),
            version: answer.version.clone(),
        }
    }
}

impl Evidence {
    /// Where the fact came from, as a person reads it. A variable's value
    /// is given: it is the person's own environment, shown to them alone.
    fn said(&self) -> String {
        match self {
            Self::Reply(question) => format!("the terminal answered {question}"),
            Self::Env(name, value) => format!("from {name}={value}"),
            Self::Default => "nothing said otherwise".to_owned(),
        }
    }
}

fn known<T>(fact: &Known<T>, shown: impl FnOnce(&T) -> String) -> (String, String) {
    match fact {
        Known::Yes(value, evidence) => (shown(value), evidence.said()),
        Known::Unknown => ("unknown".to_owned(), "the terminal did not say".to_owned()),
    }
}

fn yes_no(value: &bool) -> String {
    if *value { "yes" } else { "no" }.to_owned()
}

impl Caps {
    /// The table as the doctor page shows it: what, its value, and the
    /// evidence for it. Nothing here is logged.
    pub fn rows(&self) -> Vec<(&'static str, String, String)> {
        let depth = known(&self.depth, |depth| {
            match depth {
                Depth::NoTty => "not a terminal",
                Depth::NoColour => "no colour",
                Depth::Ansi16 => "16 colours",
                Depth::Ansi256 => "256 colours",
                Depth::TrueColour => "24-bit",
            }
            .to_owned()
        });
        let colours = known(&self.colours, |(text, ground)| {
            let hex = |[r, g, b]: &[u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
            format!("text {} on {}", hex(text), hex(ground))
        });
        let cell = known(&self.cell_pixels, |(width, height)| {
            format!("{width} by {height} pixels")
        });
        let multiplexer = match &self.multiplexer {
            Some((kind, evidence)) => {
                let name = match kind {
                    Multiplexer::Tmux => "tmux",
                    Multiplexer::Tuios => "tuios",
                    Multiplexer::Zellij => "zellij",
                    Multiplexer::Screen => "screen",
                };
                (name.to_owned(), evidence.said())
            }
            None => ("none".to_owned(), Evidence::Default.said()),
        };
        let name = match &self.version {
            Some(version) => (version.clone(), Evidence::Reply("its name").said()),
            None => ("unknown".to_owned(), "the terminal did not say".to_owned()),
        };
        let rows = [
            ("Terminal", name),
            ("Multiplexer", multiplexer),
            ("Colour", depth),
            ("Its own colours", colours),
            ("Keyboard protocol", known(&self.keyboard, yes_no)),
            ("Whole frames", known(&self.sync, yes_no)),
            (
                "Reports colour changes",
                known(&self.colour_reports, yes_no),
            ),
            ("Clipboard", known(&self.clipboard, yes_no)),
            ("Cell size", cell),
            ("Unicode", known(&self.unicode, yes_no)),
        ];
        rows.into_iter()
            .map(|(what, (value, evidence))| (what, value, evidence))
            .collect()
    }
}

#[cfg(test)]
#[path = "caps_tests.rs"]
mod tests;
