//! Markdown into blocks, in one pass, each run of letters with the bytes it
//! came from. Every construct the parser can give has an arm of its own.

use std::ops::Range;

use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use super::{Look, Role};

/// How deep quotations and lists may nest. Deeper than this is not laid
/// out as markdown at all: it is shown as the text it is.
pub const DEEPEST: usize = 16;

/// Letters that look one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Run {
    pub(super) text: String,
    pub(super) look: Look,
    pub(super) source: Option<Range<usize>>,
}

/// What a block stands inside, outermost first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Within {
    Quote,
    /// An item of a list: its mark as written, and whether this block is
    /// the item's first, which carries the mark.
    Item {
        mark: String,
        first: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Block {
    /// Prose: a paragraph or a heading.
    Text {
        runs: Vec<Run>,
        within: Vec<Within>,
    },
    /// Code, a line a run, with the language it names.
    Code {
        lines: Vec<Run>,
        language: String,
        within: Vec<Within>,
    },
    /// A table: rows of cells, the first row its head.
    Table {
        rows: Vec<Vec<Vec<Run>>>,
        within: Vec<Within>,
    },
    Rule,
}

/// The options every parse uses. Punctuation is left as written and a
/// heading takes no attributes.
const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_GFM);

enum Container {
    Quote,
    List { next: Option<u64> },
    Item { mark: String, used: bool },
}

#[derive(Default)]
struct Walk {
    blocks: Vec<Block>,
    containers: Vec<Container>,
    look: Look,
    runs: Vec<Run>,
    /// Inside a code block: its language.
    code: Option<String>,
    table: Vec<Vec<Vec<Run>>>,
    row: Vec<Vec<Run>>,
    in_table: bool,
    /// Where each open link goes.
    links: Vec<String>,
    /// Every link closed, with the block it is in, by that block's number.
    found: Vec<(usize, String)>,
    targets: Vec<String>,
    deepest: usize,
}

/// What a parse gives.
#[derive(Debug, Default)]
pub(super) struct Parsed {
    pub(super) blocks: Vec<Block>,
    /// Where each link goes, with the number of the block that shows it.
    pub(super) links: Vec<(usize, String)>,
    /// Where each link goes, once each, as a run's look numbers them.
    pub(super) targets: Vec<String>,
}

/// The number `to` has among `targets`, from 1, adding it when it is new.
/// A text with more links than a number holds has no number for the rest.
pub(super) fn numbered(targets: &mut Vec<String>, to: &str) -> u16 {
    let at = targets
        .iter()
        .position(|held| held == to)
        .unwrap_or_else(|| {
            targets.push(to.to_owned());
            targets.len() - 1
        });
    u16::try_from(at + 1).unwrap_or(0)
}

impl Walk {
    /// What the block being closed stands inside. The first block of an
    /// item takes its mark.
    fn within(&mut self) -> Vec<Within> {
        self.containers
            .iter_mut()
            .filter_map(|container| match container {
                Container::Quote => Some(Within::Quote),
                Container::List { .. } => None,
                Container::Item { mark, used } => {
                    let first = !std::mem::replace(used, true);
                    Some(Within::Item {
                        mark: mark.clone(),
                        first,
                    })
                }
            })
            .collect()
    }

    fn open(&mut self, container: Container) {
        self.containers.push(container);
        self.deepest = self.deepest.max(self.containers.len());
    }

    fn run(&mut self, text: &str, source: Option<Range<usize>>) {
        self.runs.push(Run {
            text: text.to_owned(),
            look: self.look,
            source,
        });
    }

    fn chrome(&mut self, text: String) {
        let look = Look {
            role: Role::Chrome,
            ..Look::default()
        };
        self.runs.push(Run {
            text,
            look,
            source: None,
        });
    }

    fn close_text(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        if self.in_table {
            self.row.push(runs);
        } else if !runs.is_empty() {
            let within = self.within();
            self.blocks.push(Block::Text { runs, within });
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { .. } => self.look.role = Role::Heading,
            // An alert says what kind it is in a word, on the quotation's
            // first row: its meaning is in the text, not in a colour.
            Tag::BlockQuote(kind) => {
                self.open(Container::Quote);
                let word = match kind {
                    None => return,
                    Some(BlockQuoteKind::Note) => "Note",
                    Some(BlockQuoteKind::Tip) => "Tip",
                    Some(BlockQuoteKind::Important) => "Important",
                    Some(BlockQuoteKind::Warning) => "Warning",
                    Some(BlockQuoteKind::Caution) => "Caution",
                };
                let look = Look {
                    role: Role::Chrome,
                    strong: true,
                    ..Look::default()
                };
                let within = self.within();
                self.blocks.push(Block::Text {
                    runs: vec![Run {
                        text: word.to_owned(),
                        look,
                        source: None,
                    }],
                    within,
                });
            }
            Tag::CodeBlock(kind) => {
                self.code = Some(match kind {
                    CodeBlockKind::Indented => String::new(),
                    CodeBlockKind::Fenced(language) => language.to_string(),
                });
            }
            Tag::List(first) => self.open(Container::List { next: first }),
            Tag::Item => {
                let mark = match self.containers.last_mut() {
                    Some(Container::List { next: Some(number) }) => {
                        let mark = format!("{number}.");
                        *number = number.saturating_add(1);
                        mark
                    }
                    _ => String::new(),
                };
                self.open(Container::Item { mark, used: false });
            }
            Tag::FootnoteDefinition(name) => {
                self.open(Container::Item {
                    mark: format!("[{name}]"),
                    used: false,
                });
            }
            Tag::Table(_) => self.in_table = true,
            Tag::TableHead | Tag::TableRow => self.row.clear(),
            Tag::Emphasis => self.look.emphasis = true,
            Tag::Strong => self.look.strong = true,
            Tag::Strikethrough => self.look.struck = true,
            // Only an address of the web is a link. Any other destination
            // is shown after its words like one, and offers nothing.
            Tag::Link { dest_url, .. } => {
                if super::bare::is_address(&dest_url) {
                    self.look.link = true;
                    self.look.to = numbered(&mut self.targets, &dest_url);
                }
                self.links.push(dest_url.to_string());
            }
            // An image is its words and where it is; nothing is fetched.
            Tag::Image { dest_url, .. } => {
                self.chrome("[image: ".to_owned());
                self.links.push(dest_url.to_string());
            }
            // The first three open nothing: their text says what they are.
            // The rest are not turned on, so the parser never gives them;
            // each is here so that turning one on is a decision made in
            // this file.
            Tag::Paragraph
            | Tag::HtmlBlock
            | Tag::TableCell
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Superscript
            | Tag::Subscript
            | Tag::MetadataBlock(_) => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock | TagEnd::TableCell => self.close_text(),
            TagEnd::Heading(_) => {
                self.close_text();
                self.look.role = Role::Body;
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) => {
                self.containers.pop();
            }
            // An item whose text was not in a paragraph (a tight list).
            TagEnd::Item | TagEnd::FootnoteDefinition => {
                self.close_text();
                self.containers.pop();
            }
            TagEnd::CodeBlock => {
                let language = self.code.take().unwrap_or_default();
                let lines = std::mem::take(&mut self.runs);
                let within = self.within();
                self.blocks.push(Block::Code {
                    lines,
                    language,
                    within,
                });
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                let row = std::mem::take(&mut self.row);
                self.table.push(row);
            }
            TagEnd::Table => {
                self.in_table = false;
                let rows = std::mem::take(&mut self.table);
                let within = self.within();
                self.blocks.push(Block::Table { rows, within });
            }
            TagEnd::Emphasis => self.look.emphasis = false,
            TagEnd::Strong => self.look.strong = false,
            TagEnd::Strikethrough => self.look.struck = false,
            // A link shows where it goes, after its words.
            TagEnd::Link => {
                let opens = std::mem::take(&mut self.look.link);
                self.look.to = 0;
                if let Some(to) = self.links.pop() {
                    let said = self.runs.last().map(|run| run.text.as_str());
                    if said != Some(to.as_str()) {
                        self.chrome(format!(" ({to})"));
                    }
                    if opens {
                        self.found.push((self.blocks.len(), to));
                    }
                }
            }
            TagEnd::Image => {
                let to = self.links.pop().unwrap_or_default();
                self.chrome(format!("] ({to})"));
            }
            TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Superscript
            | TagEnd::Subscript
            | TagEnd::MetadataBlock(_) => {}
        }
    }

    /// Code inside a block: a run a line, each with its own bytes.
    fn code_lines(&mut self, text: &str, range: &Range<usize>) {
        let look = Look {
            role: Role::Code,
            ..Look::default()
        };
        let mut at = range.start;
        for line in text.split_inclusive('\n') {
            let shown = line.strip_suffix('\n').unwrap_or(line);
            let shown = shown.strip_suffix('\r').unwrap_or(shown);
            self.runs.push(Run {
                text: shown.to_owned(),
                look,
                source: Some(at..at + shown.len()),
            });
            at += line.len();
        }
    }

    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) if self.code.is_some() => self.code_lines(&text, &range),
            // Raw HTML is shown as the text it is.
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.run(&text, Some(range));
            }
            Event::Code(text) => {
                self.look.code = true;
                self.run(&text, Some(range));
                self.look.code = false;
            }
            Event::FootnoteReference(name) => self.run(&format!("[{name}]"), Some(range)),
            Event::SoftBreak => self.run(" ", Some(range)),
            Event::HardBreak => self.run("\n", Some(range)),
            Event::Rule => self.blocks.push(Block::Rule),
            // A task's state is the mark of its item.
            Event::TaskListMarker(done) => {
                let mark = if done { "[x]" } else { "[ ]" };
                if let Some(Container::Item { mark: held, .. }) = self.containers.last_mut() {
                    mark.clone_into(held);
                }
            }
            // Not turned on.
            Event::InlineMath(text) | Event::DisplayMath(text) => self.run(&text, Some(range)),
        }
    }
}

/// The blocks of `source`. Text nested deeper than [`DEEPEST`] is one block
/// of the text as written.
pub(super) fn parse(source: &str) -> Parsed {
    let mut walk = Walk::default();
    for (event, range) in Parser::new_ext(source, OPTIONS).into_offset_iter() {
        walk.event(event, range);
        if walk.deepest > DEEPEST {
            return Parsed {
                blocks: plain(source),
                links: Vec::new(),
                targets: Vec::new(),
            };
        }
    }
    walk.close_text();
    Parsed {
        blocks: walk.blocks,
        links: walk.found,
        targets: walk.targets,
    }
}

/// `source` as it was written, a line a block.
fn plain(source: &str) -> Vec<Block> {
    let mut at = 0;
    source
        .split_inclusive('\n')
        .filter_map(|line| {
            let start = at;
            at += line.len();
            let shown = line.trim_end_matches(['\n', '\r']);
            (!shown.is_empty()).then(|| Block::Text {
                runs: vec![Run {
                    text: shown.to_owned(),
                    look: Look::default(),
                    source: Some(start..start + shown.len()),
                }],
                within: Vec::new(),
            })
        })
        .collect()
}
