use super::*;
use crate::palette::{color_for_depth, contrast_text, is_hex, resolve, with_alpha};
use crate::words::color_words;
use openidea_plugin::StyledDecoration;
use crate::settings::{Reach, DEFAULT_PALETTE};
use crate::huge::{HUGE_BYTES, MAX_INDEX_BYTES_PER_CALL};
use openidea_plugin::mock::MockHost;
use openidea_plugin::syntax_decorations::SyntaxDocument;
use openidea_plugin::Position;
use scanner::{scan_brackets, scan_indents, scan_words, Bracket, Lang, Kinds, Skip};


mod helpers;
use helpers::*;

// Include area files in this namespace to preserve the original test names.
include!("brackets.rs");
include!("lambdas.rs");
include!("indents.rs");
include!("variables.rs");
include!("caret_scope.rs");
include!("settings_presets.rs");
include!("huge_bench.rs");
include!("lexing.rs");
include!("lifecycle.rs");
include!("blocks.rs");
include!("fuzz.rs");
include!("review.rs");
