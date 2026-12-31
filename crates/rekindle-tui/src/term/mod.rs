//! The terminal: what it can do, what is turned on in it, and the one
//! writer to it. It is asked what it can do once, before any event is
//! read, and believed; everything turned on is owed back on every exit.

mod ask;
mod caps;
mod follow;
mod handover;
mod ledger;
mod links;
mod out;
mod read;
mod reader;
mod reply;
mod report;
mod session;
mod watch;

pub use ask::{Answered, Wire, BACKSTOP};
pub use caps::{Caps, Env, Evidence, Known, Multiplexer};
pub use follow::{Colours, Tended};
pub use handover::{hand_over, tmux_pane};
pub use ledger::{restore, Debt, Ledger};
pub use read::{Decoder, Incoming};
pub use reply::{scan, Reply, Scanned};
pub use report::{command, Doing, TerminalStatus, Wants};
pub use session::{Copied, Display, Drawn, NotCopied, Options, Session, Shape, WINDOW_TITLE};
pub use watch::{Signal, Watch};
