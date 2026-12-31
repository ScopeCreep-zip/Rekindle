//! Text from anyone, made unable to do anything but show itself.

use std::fmt;

use rekindle_types::format_chars::is_hidden_format;
use rekindle_utils::text::sanitize_for_display;
use unicode_segmentation::UnicodeSegmentation;

/// The most marks kept on one character. A letter under thousands of them
/// takes one cell and still sends every one to the terminal on each draw.
const MARKS_A_CLUSTER: usize = 8;
/// What a tab becomes: a tab's width is the terminal's to decide, and a
/// width that is not known cannot be laid out.
const TAB_SPACES: &str = "    ";

/// Text that does nothing but show itself: no control character, no
/// override of reading direction, nothing hidden, no tab. The only text
/// that becomes cells.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Safe(String);

impl Safe {
    /// `text` with its lines kept.
    pub fn block(text: &str) -> Self {
        // What is hidden goes before the text is cut into characters: a
        // hidden mark between two runs of marks would count them apart.
        let shown: String = sanitize_for_display(&text.replace("\r\n", "\n"))
            .chars()
            .filter(|character| !is_hidden_format(*character))
            .collect();
        let mut kept = String::with_capacity(shown.len());
        for cluster in shown.graphemes(true) {
            let mut marks = 0;
            for character in cluster.chars() {
                match character {
                    '\t' => kept.push_str(TAB_SPACES),
                    '\r' => kept.push('\n'),
                    character if unicode_width::UnicodeWidthChar::width(character) == Some(0) => {
                        marks += 1;
                        if marks <= MARKS_A_CLUSTER {
                            kept.push(character);
                        }
                    }
                    character => kept.push(character),
                }
            }
        }
        Self(kept)
    }

    /// `text` on one line, as a name is shown.
    pub fn line(text: &str) -> Self {
        let block = Self::block(text).0;
        Self(block.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What other people wrote stays out of logs.
impl fmt::Debug for Safe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Safe(..)")
    }
}
