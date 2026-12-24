//! The build-time check that every choice fits the screen.
//!
//! The engine lays a choice's options out [`CHOICE_WIDTH`] wide, as the eboot patch caps them,
//! and makes every button as wide as the widest line needs. Options that wrap get taller
//! buttons, [`LINE_PITCH`] taller per extra line, and the buttons below them move down
//! (`payload/choice.c`). The stack stays centred in the centre position, and in the bottom
//! position it grows upwards.
//!
//! The buttons step [`STAGGER`] pixels right per option, centred as a group, and the highlighted
//! one moves [`HIGHLIGHT_MOVE`] pixels left. A choice fails the check when a button leaves the
//! screen, the stack is taller than the screen in either position, or an option takes more
//! lines than the art has buttons for.

use font::Pro;
use psb::{Instruction, Script, SjisString};
use translation::shorten;

use super::{FONT_SIZE, LINE_GAP, Misfit, Names, expand, letters, with_names, wrapped_lines};
use crate::text::align::TEST_SCRIPTS;

/// The width choice options wrap at. The engine's own 960 px would widen the buttons past the
/// screen edges.
pub const CHOICE_WIDTH: i32 = 472;
/// The most lines an option may take: the choice frame art has buttons up to this height
/// (`images::choice::LINES_MAX`).
pub const CHOICE_LINES_MAX: usize = 3;
/// The extra height of each line after the first.
pub const LINE_PITCH: i32 = FONT_SIZE + LINE_GAP;

const SCREEN_WIDTH: i32 = 960;
const SCREEN_HEIGHT: i32 = 544;
/// The art's button width, the narrowest a button gets.
const BUTTON_WIDTH: i32 = 665;
/// A button's width beyond its text: 32 px before the text and 158 px after it.
const BUTTON_PADDING: i32 = 190;
const BUTTON_HEIGHT: i32 = 64;
/// From one button's top to the next one's, for one-line buttons.
const BUTTON_PITCH: i32 = 72;
pub const STAGGER: i32 = 30;
pub const HIGHLIGHT_MOVE: i32 = 8;
/// The first button's top in the centre position, for an odd and an even count of options.
const CENTRE_ODD: i32 = 240;
const CENTRE_EVEN: i32 = 207;
/// The bottom position puts the first one-line button here, less a pitch per option.
const BOTTOM: i32 = 513;
/// Ends a choice: `F1[id] 'option' #n ... #count #1 #var 1F`.
const CHOICE_END: u8 = 0x1F;

/// A choice as the patched engine lays it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceLayout {
    /// The script's archive ID.
    pub script: u32,
    /// The choice's message ID.
    pub choice: u32,
    pub options: Vec<Vec<u8>>,
    /// The lines each option takes.
    pub lines: Vec<usize>,
    /// The buttons' width.
    pub width: i32,
}

/// How far a choice's buttons stay from the screen edges, in pixels. Negative when a button
/// leaves the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub left: i32,
    pub right: i32,
    /// Above and below the stack in the centre position.
    pub centre_top: i32,
    pub centre_bottom: i32,
    /// Above and below the stack in the bottom position.
    pub bottom_top: i32,
    pub bottom_bottom: i32,
}

impl Margins {
    /// The smallest margin.
    #[must_use]
    pub fn min(self) -> i32 {
        [
            self.left,
            self.right,
            self.centre_top,
            self.centre_bottom,
            self.bottom_top,
            self.bottom_bottom,
        ]
        .into_iter()
        .min()
        .unwrap_or(0)
    }
}

impl ChoiceLayout {
    /// The stack's height: every button plus the gaps between them.
    #[must_use]
    pub fn height(&self) -> i32 {
        BUTTON_PITCH * self.count() - (BUTTON_PITCH - BUTTON_HEIGHT) + self.extra()
    }

    #[must_use]
    pub fn margins(&self) -> Margins {
        let count = self.count();
        let even = count % 2 == 0;
        let base = (SCREEN_WIDTH - self.width) / 2 - STAGGER * (count / 2)
            + if even { STAGGER / 2 } else { 0 };
        let right = base + STAGGER * (count - 1) + self.width;
        let centre = if even {
            CENTRE_EVEN - (BUTTON_PITCH * count - 2 * BUTTON_PITCH) / 2
        } else {
            CENTRE_ODD - (BUTTON_PITCH * count - BUTTON_PITCH) / 2
        } - self.extra() / 2;
        let bottom = BOTTOM - BUTTON_PITCH * count - self.extra();
        Margins {
            left: base - HIGHLIGHT_MOVE,
            right: SCREEN_WIDTH - right,
            centre_top: centre,
            centre_bottom: SCREEN_HEIGHT - (centre + self.height()),
            bottom_top: bottom,
            bottom_bottom: SCREEN_HEIGHT - (bottom + self.height()),
        }
    }

    /// The options that take more than [`CHOICE_LINES_MAX`] lines, or else the longest one when a
    /// button leaves the screen in either position.
    #[must_use]
    pub fn check(&self) -> Vec<Misfit> {
        let misfit = |option: usize, what: String| Misfit {
            at: (self.script, self.option_id(option)),
            text: self.options[option].clone(),
            what,
        };
        let options = || self.lines.iter().copied().enumerate();
        let too_long: Vec<Misfit> = options()
            .filter(|&(_, lines)| lines > CHOICE_LINES_MAX)
            .map(|(option, lines)| {
                let text = &self.options[option];
                let what = format!(
                    "takes {lines} lines{}. A choice has room for {CHOICE_LINES_MAX}. {}",
                    with_names(text),
                    shorten(letters(text), lines, CHOICE_LINES_MAX)
                );
                misfit(option, what)
            })
            .collect();
        let overflow = -self.margins().min();
        if !too_long.is_empty() || overflow <= 0 {
            return too_long;
        }
        let longest = options().max_by_key(|&(_, lines)| lines);
        longest
            .map(|(option, _)| {
                let lines = self.lines.iter().sum::<usize>();
                let excess = overflow.unsigned_abs().div_ceil(LINE_PITCH.unsigned_abs());
                let what = format!(
                    "is the longest of {} options that take {lines} lines together, which leaves \
                     the screen. Shorten the options until they take {excess} fewer.",
                    self.options.len()
                );
                misfit(option, what)
            })
            .into_iter()
            .collect()
    }

    /// The ID of an option. The options are pushed last to first, and the first one has the
    /// choice's ID.
    fn option_id(&self, option: usize) -> u32 {
        let from_first = self.options.len() - 1 - option;
        self.choice + u32::try_from(from_first).unwrap_or(u32::MAX)
    }

    fn count(&self) -> i32 {
        i32::try_from(self.lines.len()).unwrap_or(i32::MAX)
    }

    /// How much taller the stack is than one of one-line buttons.
    fn extra(&self) -> i32 {
        self.lines
            .iter()
            .map(|&lines| LINE_PITCH * (i32::try_from(lines).unwrap_or(i32::MAX) - 1))
            .sum()
    }
}

/// Lays out a choice's options as the engine does with the run-time word wrap, names expanded.
#[must_use]
pub fn layout(
    script: u32,
    choice: u32,
    options: &[&[u8]],
    pro: &Pro,
    names: Names,
) -> ChoiceLayout {
    let lines: Vec<_> = options
        .iter()
        .map(|option| wrapped_lines(&expand(option, names), pro, FONT_SIZE, |_| CHOICE_WIDTH))
        .collect();
    let widest = lines
        .iter()
        .flatten()
        .map(|line| line.width)
        .max()
        .unwrap_or(0);
    ChoiceLayout {
        script,
        choice,
        options: options.iter().map(|option| option.to_vec()).collect(),
        lines: lines.iter().map(Vec::len).collect(),
        width: BUTTON_WIDTH.max(widest + BUTTON_PADDING),
    }
}

/// Every choice of `scripts` laid out with `names`. The developer test scripts are skipped.
#[must_use]
pub fn choices(scripts: &[(u32, Script)], pro: &Pro, names: Names) -> Vec<ChoiceLayout> {
    let mut found = Vec::new();
    for (id, script) in scripts {
        if TEST_SCRIPTS.contains(id) {
            continue;
        }
        for (at, instruction) in script.instructions.iter().enumerate() {
            let Instruction::Message(choice) = *instruction else {
                continue;
            };
            let Some(options) = options(&script.instructions[at + 1..]) else {
                continue;
            };
            let bytes: Vec<&[u8]> = options.iter().map(|option| option.as_bytes()).collect();
            found.push(layout(*id, choice, &bytes, pro, names));
        }
    }
    found
}

/// The options of `'option' #n ... #count #1 #var 1F`, given the instructions after `F1`.
fn options(after: &[Instruction]) -> Option<Vec<&SjisString>> {
    let mut options = Vec::new();
    for instruction in after {
        match instruction {
            Instruction::Str(option) => options.push(option),
            Instruction::Int(_) | Instruction::Ref(_) => {}
            Instruction::Op(CHOICE_END) => return (!options.is_empty()).then_some(options),
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use font::{Metrics, Pro};

    use super::{CHOICE_LINES_MAX, LINE_PITCH, Names, layout};

    const SLOTS: u32 = 8064;

    /// A font whose every ASCII glyph is 16 px.
    fn pro() -> Pro {
        let mut bytes = SLOTS.to_le_bytes().to_vec();
        bytes.resize(16 + SLOTS as usize * 3, 0);
        let mut pro = Pro::parse(&bytes).expect("parses");
        for code in 0x20..0x7F {
            let metrics = Metrics {
                left: 0,
                top: 0,
                advance: 16,
            };
            pro.set(code, metrics).expect("has a slot");
        }
        pro
    }

    const NAMES: Names = Names {
        surname: b"WWWWWWWWWWWWWWWW",
        given: b"WWWWWWWWWWWWWWWW",
        fixed: [b"WWWWWWWWWWWWWWWW"; 4],
    };

    /// Words of 4 letters and a space: 80 px each, so 6 words, 464 px, fill a 472 px line.
    fn words(count: usize) -> Vec<u8> {
        vec!["abcd"; count].join(" ").into_bytes()
    }

    fn lay_out(options: &[Vec<u8>]) -> super::ChoiceLayout {
        let options: Vec<&[u8]> = options.iter().map(Vec::as_slice).collect();
        layout(1, 2, &options, &pro(), NAMES)
    }

    #[test]
    fn long_options_wrap_into_taller_buttons_of_the_art_width() {
        let choice = lay_out(&[words(7), words(13), words(2)]);
        assert_eq!(choice.lines, [2, 3, 1]);
        assert_eq!(choice.width, 665);
        assert_eq!(choice.height(), 3 * 72 - 8 + 3 * LINE_PITCH);
    }

    #[test]
    fn the_stack_stays_centred_or_grows_up_from_the_bottom() {
        let short = lay_out(&[words(2), words(2), words(2)]);
        let tall = lay_out(&[words(7), words(2), words(2)]);
        let (short, tall) = (short.margins(), tall.margins());
        // The engine's own layout: 3 buttons from y = 168 in the centre, up to y = 505 at the
        // bottom, and from x = 117 with the stagger.
        assert_eq!((short.centre_top, short.centre_bottom), (168, 544 - 376));
        assert_eq!((short.bottom_top, short.bottom_bottom), (297, 39));
        assert_eq!((short.left, short.right), (117 - 8, 960 - 842));
        assert_eq!(tall.centre_top, short.centre_top - LINE_PITCH / 2);
        assert_eq!(tall.bottom_top, short.bottom_top - LINE_PITCH);
        assert_eq!(tall.bottom_bottom, short.bottom_bottom);
    }

    #[test]
    fn names_count_toward_the_lines() {
        let named = psb::SjisString::encode("＊Ａ ＊Ｂ").expect("encodes");
        let options: [&[u8]; 1] = [named.as_bytes()];
        assert_eq!(layout(1, 2, &options, &pro(), NAMES).lines, [2]);
    }

    #[test]
    fn a_stack_taller_than_the_screen_fails() {
        let tall = vec![words(13); 3];
        assert_eq!(lay_out(&tall).lines, [3; 3]);
        assert_eq!(lay_out(&tall).check(), []);
        let taller = lay_out(&vec![words(13); 4]).check();
        assert_eq!(taller.len(), 1);
        assert_eq!(
            taller[0].what,
            "is the longest of 4 options that take 12 lines together, which leaves the screen. \
             Shorten the options until they take 3 fewer."
        );
    }

    #[test]
    fn an_option_longer_than_the_art_fails() {
        let longest = lay_out(&[words(19)]);
        assert_eq!(longest.lines, [CHOICE_LINES_MAX + 1]);
        let misfits = longest.check();
        assert_eq!((misfits.len(), misfits[0].at), (1, (1, 2)));
        assert_eq!(
            misfits[0].what,
            "takes 4 lines. A choice has room for 3. Shorten it by about 24 letters."
        );
    }

    #[test]
    fn a_word_wider_than_the_line_breaks_inside_the_button() {
        let wide = lay_out(&[vec![b'a'; 40]]);
        assert_eq!(wide.lines, [2]);
        assert_eq!(wide.width, 665);
    }
}

/// Lays out every choice of the real English scripts with the English font's `merged.pro` and
/// two 16-letter names of the widest letter: every choice fits the screen. Needs
/// `CLANNADVITA_VITA_DIR` and `CLANNADVITA_STEAM_DIR`, otherwise it skips.
/// `CLANNADVITA_REVIEW_DIR` makes it write `choices.tsv`, IDs only.
#[cfg(test)]
mod golden {
    use std::fmt::Write as _;
    use std::path::PathBuf;
    use std::{env, fs};

    use translation::Translation;

    use super::{ChoiceLayout, choices};
    use crate::wrap::{widest_letter, widest_names};
    use crate::{NAME_MAX, write_text};

    #[test]
    fn every_choice_fits_the_screen() {
        let (Some(vita), Some(steam)) = (
            env::var_os("CLANNADVITA_VITA_DIR").map(PathBuf::from),
            env::var_os("CLANNADVITA_STEAM_DIR").map(PathBuf::from),
        ) else {
            eprintln!("skipped: set CLANNADVITA_VITA_DIR and CLANNADVITA_STEAM_DIR");
            return;
        };
        let translation = Translation::english().expect("the shipped translation");
        let written = write_text(&vita, &steam, &translation).expect("English text");
        let (scripts, metrics) = (written.text.scripts, written.fonts.merged);
        let longest = vec![widest_letter(&metrics); NAME_MAX];
        let names = widest_names(&longest, &written.payload.names, &metrics);
        let layouts = choices(&scripts, &metrics, names);

        let mut tsv = String::from(
            "script\tchoice\tlines\theight\tleft\tright\tcentre_top\tcentre_bottom\tbottom_top\n",
        );
        for choice in &layouts {
            let margins = choice.margins();
            let lines: Vec<String> = choice.lines.iter().map(ToString::to_string).collect();
            let _ = writeln!(
                tsv,
                "{:07x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                choice.script,
                choice.choice,
                lines.join(","),
                choice.height(),
                margins.left,
                margins.right,
                margins.centre_top,
                margins.centre_bottom,
                margins.bottom_top,
            );
        }
        if let Some(dir) = env::var_os("CLANNADVITA_REVIEW_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir).expect("review directory");
            fs::write(dir.join("choices.tsv"), tsv).expect("writes choices.tsv");
        }

        let wrapped = layouts
            .iter()
            .filter(|choice| choice.lines.iter().any(|&lines| lines > 1))
            .count();
        let three_lines = layouts
            .iter()
            .flat_map(|choice| &choice.lines)
            .filter(|&&lines| lines == 3)
            .count();
        let tallest = layouts
            .iter()
            .max_by_key(|choice| choice.height())
            .expect("choices");
        let tightest =
            |margin: fn(&ChoiceLayout) -> i32| layouts.iter().map(margin).min().expect("choices");
        eprintln!(
            "{} choices, {wrapped} wrap, {three_lines} options on 3 lines; tallest {:07x}/{} {:?} \
             {} px, margins {:?}",
            layouts.len(),
            tallest.script,
            tallest.choice,
            tallest.lines,
            tallest.height(),
            tallest.margins(),
        );
        eprintln!(
            "tightest: left {} right {} centre top {} centre bottom {} bottom top {}",
            tightest(|choice| choice.margins().left),
            tightest(|choice| choice.margins().right),
            tightest(|choice| choice.margins().centre_top),
            tightest(|choice| choice.margins().centre_bottom),
            tightest(|choice| choice.margins().bottom_top),
        );
        for choice in &layouts {
            assert_eq!(choice.check(), []);
        }
    }
}
