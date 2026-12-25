# Translating the patch

Nagisa can build the CLANNAD Vita patch in your language. You write the texts, and the patcher draws the images, movies and fonts from them. You don't need to program.

The repository holds this guide as `docs/translating.md`. The download holds it as `TRANSLATING.md`.

## Requirements

- The patcher, unpacked from its zip, with all its files kept together.
- Your copy of the Vita game and your Steam copy of CLANNAD, as `README.txt` describes. The Steam copy must be unmodified. When you installed a fan translation into it, take the translated `Seen.txt` out first, then verify the game's files in Steam.
- A text editor that saves UTF-8, such as Notepad, Notepad++ or VS Code. VS Code also marks mistakes in `translation.json` as you type.
- A Vita, or the [Vita3K](https://vita3k.org) emulator, to look at the result.

## The translation folder

The patcher reads a folder called `translation` next to the executable. Every file in it is optional:

```text
Nagisa/
  nagisa.exe
  translation/
    translation.json      menus, images, manual, credits, names and the story's lines
    Seen.txt              the story, from a translation of the Steam release
    overrides/
      g00/                pictures that replace Steam's
      op00.mp4            a movie that replaces the opening
      ed00.mp4            a movie that replaces the ending
```

The names must match exactly, capitals included. The patcher reports any other file, except a README and the files that Windows and macOS leave behind.

A text comes from the first of these places that has it:

1. `translation.json`.
2. Your translated `Seen.txt`.
3. Steam's English, or Nagisa's own.

With a `Seen.txt` in the folder, the patcher writes the whole story into the [`lines`](#lines) section of `translation.json`. You can then edit any line there. A line that you haven't edited keeps following `Seen.txt`.

## Quick start with a Steam fan translation

A fan translation of the Steam release replaces its `Seen.txt`. The patcher can take the whole story from that file.

1. Copy the translated `Seen.txt` into `translation/`.
2. Open `translation/translation.json` and set `language` to the name of your language.
3. Run the patcher. It lists everything that doesn't fit yet (see [The report](#the-report)).
4. When the report says that a character "no longer shows as itself", fill in [`characters`](#characters).
5. Run the patcher again, until the report is gone.
6. Translate the rest of `translation.json`: the menus, the manual, the credits, the names of speakers and the lines that only the Vita has.
7. Correct the story where you want to. The patcher has written every line of it into [`lines`](#lines).

Close `translation.json` in your editor before you run the patcher, and open it again after. Otherwise your editor may save an older copy over the new one.

## Quick start from nothing

1. Copy `Seen.txt` from your Steam CLANNAD folder into `translation/`.
2. Run the patcher once. It writes every line of the story into the `lines` section of `translation/translation.json`, in English and in the order of the story. You may close the patcher once it has printed how many lines it wrote.
3. Open `translation/translation.json` and set `language` to the name of your language.
4. Translate the texts between the quotation marks on the right. Never change the IDs on the left.
5. Run the patcher often. It lists the texts that don't fit. Save and close the file first, and open it again after.

You can translate the story bit by bit. What you haven't translated yet stays in English. Keep `Seen.txt` in the folder while you work.

## translation.json

The file that comes with the patcher holds all of Nagisa's own English. Some of its entries are blank, because their English is Steam's. Fill one in to replace it.

When you leave one blank, its text comes from here:

- `save_labels`, `glossary`, and the blank entries of `system`: your `Seen.txt`. Without one, they stay in English.
- `speakers` and `opening_cards`: always Steam's English, even with a translated `Seen.txt`. Translate these in `translation.json`.

Any other entry that you leave blank or remove stays in English. The patcher prints how many do. Story lines are the exception: with a `Seen.txt`, the patcher fills them in again.

These rules hold for every entry:

- Keep the quotation marks, braces and commas. When one is missing, the patcher names the line and column.
- Write a quotation mark inside a text as `\"`. Other backslashes aren't allowed.
- Write accented letters as they are, such as `é`.
- Write a line break as `{break}`.

### language

The name of the translation, which the patcher prints and the patch's README names:

```json
"language": "Español"
```

### characters

You need this section only when your `Seen.txt` comes from a fan translation.

`Seen.txt` can't store letters such as `é`. A fan translation stores another character instead, mostly a small Japanese one, so `café` may be stored as `caf｢`. List each of those characters with the letter that it stands for:

```json
"characters": {
  "｢": "é",
  "､": "ó"
}
```

The characters differ between fan translations. To find yours:

1. Run the patcher. The report names each small Japanese character once, and quotes a text that has it.
2. Work out the letter from the word. `caf｢` must be `café`, so `｢` is `é`.
3. Write the character on the left and the letter on the right. Copy the character from the report.
4. Run the patcher again. It corrects every line that you haven't edited.

List every character that the report names, even when the game's font has its letter built in.

The report finds only the small Japanese characters. When the story shows another wrong character in the game, add it here too. When the name of a save shows one, write that name in [`save_labels`](#save_labels) instead, since this section doesn't change it.

### system

The game's prompts, buttons and messages:

```json
"system": {
  "yes": "Sí",
  "save_prompt": "{center}¿Guardar aquí?"
}
```

- `skip_progress` may take 43 bytes. The names in the system's save list, `save_list_system_data`, `save_list_quick_save` and `save_list_save_data`, may take 23, 23 and 19. An accented letter takes one byte in `skip_progress` and two in the save list.
- `honorific_san` and `honorific_kun` follow the player's name in the story, and may take 15 bytes.
- `glossary_notice` shows when a glossary entry unlocks. The `name_...` entries are names that change as the story goes on, and may take 31 bytes. Both are blank, since they are Steam's.

### dates

The months and weekdays, and how a date is written:

```json
"dates": {
  "months": ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
  "weekdays": {"monday": "lun.", "tuesday": "mar."},
  "label": "{day} de {month} ({weekday})",
  "short_months": ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"],
  "save_slot": "{day} {month} {year}"
}
```

`label` is the name of a save, and may be 215 pixels wide. `save_slot` is the time stamp beside it, with the month from `short_months`, and may be 182 pixels wide. Both lists of months need all 12.

### save_labels

The names of saves that are no date, such as a chapter:

```json
"save_labels": {
  "prologue": "Prólogo"
}
```

Each may be 215 pixels wide.

### speakers

The names above the story text, by the English name that Steam shows:

```json
"speakers": {
  "Teacher": "Profesora"
}
```

A name may take 39 bytes. When several characters speak at once, their names share those 39 bytes, joined by `speaker_joiner` of the `system` section.

### lines

The lines of the story, by their ID:

```json
"lines": {
  "05a743b:496": "¡Enhorabuena, hermana!",
  "658ef23:58": "{size:156}*¡ZAS!*",
  "a9a275b:1": "¿Quieres {term:12}té{/term}, {given_name}?"
}
```

An ID is the number of the game's script in hexadecimal, a colon, then the number of the message. The report names the same IDs.

The file comes with 141 lines that only the Vita has. With a `Seen.txt` in the folder, the patcher adds every other line and every option of a choice, about 103,000 in all. They come in the order of the story, one scene after the other. The file then takes about 10 MB, which VS Code handles well. Notepad may be slow.

With a `Seen.txt` in the folder, each run of the patcher treats a line by what you did with it:

- A line that you haven't edited follows `Seen.txt`. When you replace `Seen.txt` or change `characters`, the next run updates it.
- A line that you have edited wins over `Seen.txt`. The patcher never changes it.
- A line that you deleted or left blank is filled in from `Seen.txt` again.

These rules hold for the text:

- Keep the tokens of a line, such as `{click}` (see [Tokens](#tokens)).
- `％Ａ`, `％Ｂ`, `％Ｃ` and `％Ｄ` stand for names that change as the story goes on. Keep them as they are.
- `{term:12}` and `{/term}` stand around a term of the glossary. The number is that of its entry. The term shows in red, and the player can open its entry. Translate the words between them.
- When you leave out a term, reading the line still unlocks its entry.
- An option of a choice takes no tokens but `{surname}` and `{given_name}`.

The patcher writes the file only after it has read a whole `Seen.txt` with the structure that it needs. When it can't replace the file, it says so and builds the patch all the same. A line that the file can't hold, such as a blank one, stays in `Seen.txt` alone. The patcher prints how many there are.

### generated

The last section of the file, which the patcher writes:

```json
"generated": {
  "a9a275b:1": "9ce0c48ade79"
}
```

It holds a short fingerprint of each line that the patcher took from `Seen.txt`. The patcher uses it to tell the lines that you have edited from the others. Leave it alone. When you delete it, every line counts as yours and no longer follows `Seen.txt`.

Without a `Seen.txt` in the folder, the patcher ignores the section, uses every line as it stands and writes nothing.

### glossary

The entries of the Dangopedia, by the number that its page shows:

```json
"glossary": {
  "1": {
    "term": "Un término",
    "text": "Lo que significa."
  }
}
```

A term may take two lines on the page. A text may be of any length.

### opening_cards

The eight names on the opening movie's cards:

```json
"opening_cards": {
  "fuko_ibuki": "Fuko Ibuki"
}
```

### images and manual

The text of the redrawn images, and of the game's 26 manual pages:

```json
"images": {
  "config_text": {
    "font": "Letra"
  }
},
"manual": {
  "page_001": {
    "title": "Índice"
  }
}
```

A text that is too long for its place is drawn smaller. The patcher stops at 60% of its size or at 13.5 pixels, whichever is larger, because smaller text is hard to read. The smallest text of the English images is 13.8 pixels. Longer texts of the manual wrap by themselves.

### credits

The headings, roles and characters of the staff rolls. The names of people and companies stay as they are:

```json
"credits": {
  "planning": "Planificación"
}
```

The five roles `planning`, `original_picture`, `scenario`, `music` and `graphics` also show on small title cards in the ending movie, so keep them short.

## Tokens

A token in braces stands for something that isn't text. A token works only in the sections listed here:

| Token | Where | Meaning |
|---|---|---|
| `{break}` | `system`, `lines`, `images`, `manual` | A line break |
| `{center}` | `system`, `lines` | Centres the line |
| `{click}` | `lines` | A pause until the player presses a button, in lines that show in parts |
| `{size:156}` | `lines` | The size of the text after it, in percent. `{size:0}` goes back to normal |
| `{surname}`, `{given_name}` | `lines` | The player's name |
| `{term:12}` | `lines` | Starts a term of glossary entry 12, in red |
| `{/term}` | `lines` | Ends the term |
| `{month}`, `{day}`, `{weekday}` | `dates.label` | The parts of the date |
| `{month}`, `{day}`, `{year}` | `dates.save_slot` | The parts of the date |

### Styles and buttons in images

Texts of `images` and `manual` may change style and show button icons. Copy these from the English text of the same entry:

| Markup | Meaning |
|---|---|
| `{man-em}` | Bold words in the manual, until `{}` |
| `{man-link}` | A reference to another page of the manual, until `{}` |
| `{cfg-help-key}` | The name of a setting in its help text, until `{}` |
| `{note-mark}` | The ♪ of the violin note, until `{}` |
| `{}` | Back to the normal style |
| `{@○}`, `{@×}`, `{@△}`, `{@□}`, `{@L}`, `{@R}`, `{@L1}`, `{@R1}`, `{@L2}`, `{@R2}` | A button icon in the manual |
| `{@ui-×}`, `{@ui-□}`, `{@ui-△}`, `{@ui-L}`, `{@ui-R}` | A button icon on the Dangopedia page |

For example: `"Press {@○} to open it. {man-link}→ See p.12{}"`.

## Supported letters

The story, the menus' prompts and the save screen use the game's text font:

- The plain Latin letters, digits and punctuation always work.
- These 15 letters are built in: `à â ç è é ê ë î ï ñ ô ö ù û ü`.
- Your translation may use up to 48 other letters, such as `ó`, `¿` or `É`. A capital counts as a letter of its own.
- Greek and Cyrillic letters work, but show in the game's wide Japanese style. A speaker's name takes two bytes for each.

The images, the manual and the opening's cards have only the letters of Western European languages (Latin-1), such as `ß`, `ø` and `¿`. They lack `ő`, `ł`, `œ` and all Greek and Cyrillic letters. The patcher reports each one that is missing, and builds no patch until you replace it. Write a plain letter there, such as `l` for `ł`. The staff rolls use the font of the story, which has more letters.

Two lines of the story also show as images: `ce87696:479` and `ce87696:481`. They may use only the letters of the images. When the report names one of them, change it in [`lines`](#lines).

The player's name takes only the letters A to Z without accents, and digits.

## Seen.txt

`Seen.txt` must be a translated copy of Steam's own file. The patcher pairs each line of the Vita with a line of Steam's English, then takes your line from the same place. So your file must keep the structure:

- Keep every scene, and add none.
- Keep every line, choice and voice of a scene in its order.
- Keep the number of options of each choice, and of the titles, character names and glossary entries that a scene sets.
- Keep the version of the engine that Steam's file uses, 10002. When the report says that yours has another, someone who knows RealLive tools must build the file again.

You may change all text and the speaker tags. The patcher ignores the tags and takes the speakers from Steam's file.

The strings that set the title of Steam's window are the names of saves on the Vita. The patcher reads them as Windows-1252, as Windows shows them, and doesn't apply `characters` to them. A translation whose language uses another encoding, such as Polish, shows wrong letters there, and the report can't tell. Write those names in [`save_labels`](#save_labels).

## Lines that are too long

The message window shows 3 lines. The patcher splits a longer message over up to 4 windows by itself. It measures each message with the longest names a player can enter, 16 letters each, so a line may be too long though it fits with the default names.

An option of a choice may take 3 lines.

## Overrides: pictures and movies

`overrides/` replaces pictures and movies whose text is drawn into them. Text that Nagisa draws itself is in `translation.json`.

### Pictures

1. Convert Steam's `g00/<name>.g00` to a PNG with a tool for RealLive's g00 files.
2. Change its text, and keep its size.
3. Save it as `overrides/g00/<name>.png`, with the same capitals. A `.g00` file works too.

`MN_DANGO_HL_TERMS` and `MN_DANGO_NOTIF` must be `.g00` files. They hold a ticked and an unticked box in the same place, which a PNG can't. A `.g00` file of any picture of the Dangopedia page must keep Steam's regions.

These pictures can be replaced:

**Dates.** The date cards of the story.

- 471×80: `SCLA0414`, `SCLA0415`, `SCLA0416`, `SCLA0417`, `SCLA0418`, `SCLA0419`, `SCLA0420`, `SCLA0421`, `SCLA0422`, `SCLA0423`, `SCLA0424`, `SCLA0425`, `SCLA0426`, `SCLA0427`, `SCLA0428`, `SCLA0429`, `SCLA0430`, `SCLA0501`, `SCLA0502`, `SCLA0503`, `SCLA0504`, `SCLA0505`, `SCLA0506`, `SCLA0507`, `SCLA0508`, `SCLA0509`, `SCLA0510`, `SCLA0511`, `SCLA0512`, `SCLA0513`, `SCLA0514`, `SCLA0515`, `SCLA0516`, `SCLA0517`, `SCLA0518`, `SCLB0405`, `SCLB0406`, `SCLB0407`, `SCLB0408`, `SCLB0409`, `SCLB0410`, `SCLB0411`, `SCLB0412`, `SCLB0413`, `SCLB0414`, `SCLB0415`, `SCLB0416`, `SCLB0417`, `SCLB0418`, `SCLB0419`, `SCLB0420`, `SCLB0421`, `SCLB0422`, `SCLB0423`, `SCLB0424`, `SCLB0425`, `SCLB0426`, `SCLB0427`, `SCLB0428`, `SCLB0429`, `SCLB0430`, `SCLB0501`, `SCLB0502`, `SCLB0503`, `SCLB0504`, `SCLB0505`, `SCLB0506`, `SCLB0507`, `SCLB0508`, `SCLB0509`, `SCLB0510`, `SCLB0511`, `SCLB0512`, `SCLB0513`, `SCLB0514`, `SCLB0515`, `SCLB0516`, `SCLB0517`, `SCLB0518`, `SCLB0519`, `SCLB0520`, `SCLB0521`, `SCLB0522`, `SCLB0523`, `SCLB0524`

**Full-screen narration.** Text over the whole screen.

- 1280×960: `FGMS01`, `FGMS02`, `FGMS03`, `FGMS04`, `FGMS05`, `FGMS06`, `FGMS07`, `FGMS08`, `FGMS09`, `FGMS11`, `FGMS12`, `FGMS13`, `FGMS14`, `FGMS15`, `FGMS16`, `FGMS17`, `FGMS18`, `FGMS19`, `FGMS20`, `FGMS21`, `FGMS22`, `FGMS23`, `FGMS32`, `FGMS33`, `FGMS34`, `FGMS35`, `FGMS36`, `FGMS37`, `FGMS38`, `FGMS39`, `FGMS40`, `FGMS41`, `FGMS42`, `FGMS43`, `FGMS44`, `FGMS45`, `FGMS46`, `FGMS47`, `FGMS48`, `FGMS49`

**CD covers.** Covers of CDs that the story shows.

- 1280×960: `FGCD01`, `FGCD02`, `FGCD03`, `FGCD04`, `FGCD05`, `FGCD06`

**Suitcase lines.** Single lines of text.

- 578×50: `KTC01_01`
- 958×50: `KTC01_02`, `KTC05_01`
- 924×50: `KTC01_03`
- 612×50: `KTC01_04`
- 703×50: `KTC01_05`
- 187×50: `KTC03_01`
- 351×50: `KTC03_02`
- 693×50: `KTC03_03`
- 527×50: `KTC03_04`
- 311×50: `KTC04_01`, `KTC04_02`
- 329×50: `KTC04_03`, `KTC05_06`
- 669×50: `KTC04_04`
- 382×50: `KTC05_02`
- 759×50: `KTC05_03`
- 369×50: `KTC05_04`
- 726×50: `KTC05_05`
- 277×50: `KTC06_01`

**Titles of the Illusionary World.** 45 frames of a fade, one above the other. Each is 56 rows tall and shows columns 0 to 524.

- 540×2520: `SFWEC20`, `SFWEC21`, `SFWEC22`, `SFWEC23`, `SFWEC24`, `SFWEC25`, `SFWEC26`, `SFWEC27`, `SFWEC28`, `SFWEC29`, `SFWEC30`, `SFWEC31`

**Fading lines.** 45 frames of a fade, one above the other. Each is 40 rows tall.

- 1280×1800: `SPAPA00`, `SPAPA10`

**Name card.** A name in large letters.

- 564×170: `SNTEN00`

**Closing poem.** Six lines of text. See the table of cuts below.

- 700×240: `SZZD20`

**Lyrics of the ending movie.** Each has two blocks. Keep the upper one in rows 25 to 104 and the lower one in rows 905 to 954. The space between them doesn't show.

- 1280×960: `ED2_JA1`, `ED2_JA2`, `ED2_JA3`, `ED2_JA4`, `ED2_JA5`, `ED2_JA6`, `ED2_JA7`, `ED2_JA9`, `ED2_JA10`, `ED2_JA11`, `ED2_JA12`, `ED2_JA13`, `ED2_JA14`, `ED2_JA15`, `ED2_JA16`, `ED2_JA19`, `ED2_JA21`, `ED2_JA22`, `ED2_JA23`

**Pictures of the ending movie.** They have no text. The movie shows about 725 of their 960 rows. `ED2_BORD` is the white border under the lyrics.

- 1280×960: `FGNG20`, `ED1_01`, `ED1_02`, `ED1_03`, `ED1_04`, `ED2_01`, `ED2_02`, `ED3_01`, `ED3_02`, `ED3_03`, `ED3_04`, `ED3_05`, `ED3_06`, `ED3_07`, `ED3_08`, `ED3_09`, `ED3_10`, `ED3_11`, `ED3_12`, `ED3_13`, `ED3_14`, `ED3_15`, `ED4_01`, `ED4_02`, `ED2_BORD`

**Dangopedia page.** `MN_DANGO_BG` holds the page's title. The others are its buttons, tabs and badges.

- 1280×960: `MN_DANGO_BG`
- 411×46: `MN_DANGO_HL_TERMS`, `MN_DANGO_NOTIF`
- 375×26: `MN_DANGO_SELFRAME`
- 55×22: `MN_SLB_NEW00`
- 116×184: `MN_SLB_BTN01`
- 42×120: `MN_SLB_PAGE00`, `MN_SLB_PAGE01`, `MN_SLB_PAGE02`, `MN_SLB_PAGE03`, `MN_SLB_PAGE04`

### Visible parts of a picture

The Vita's screen is wider than Steam's, so the patch doesn't show every part of a picture. Columns and rows count from 0 at the top left.

| Pictures | What shows |
|---|---|
| `FGMS*` | Columns 128 to 1151 and rows 118 to 842. `FGMS09`, `FGMS19` and `FGMS43` show a little more |
| `SCLA*`, `SCLB*` | Rows 8 to 71 |

Six pictures hold lines that are too long for the Vita. The patch cuts them between two words and stacks the pieces. Your picture needs a gap between two words at the same place:

| Picture | Rows | Cut | Must be clear |
|---|---|---|---|
| `KTC01_02` | all | 458 | Columns 457 and 458 |
| `KTC01_03` | all | 495 | Columns 494 and 495 |
| `KTC01_05` | all | 298 | Columns 297 and 298 |
| `KTC03_03` | all | 418 | Columns 417 and 418 |
| `KTC03_04` | all | 339 | Columns 338 and 339 |
| `SZZD20` | 0 to 3 | none | The whole width |
| `SZZD20` | 4 to 43 | none | All but columns 300 to 396 |
| `SZZD20` | 44 to 83 | none | All but columns 181 to 515 |
| `SZZD20` | 84 to 123 | 326 to 338 | All but columns 44 to 325 and 339 to 654 |
| `SZZD20` | 124 to 163 | 330 to 336 | All but columns 102 to 329 and 337 to 594 |
| `SZZD20` | 164 to 203 | none | All but columns 190 to 507 |
| `SZZD20` | 204 to 239 | 313 to 322 | All but columns 78 to 312 and 323 to 618 |

A faint glow may cross a cut.

### Movies

`op00.mp4` replaces the whole opening, and `ed00.mp4` the whole ending movie. The patch then draws no lyrics, name cards or credits on them. The staff rolls inside the game stay Nagisa's.

- Export H.264 or HEVC. AV1 doesn't work.
- Make the movie as long as the game's, to within a second: 152.4 s for the opening and 282.0 s for the ending. A shorter one holds its last frame, and a longer one is cut.
- Use a 16:9 picture, such as 1280×720, or the Vita's 960×544.
- Any frame rate works. The patch converts it to 29.97 frames per second.
- The sound is ignored. The patch keeps the game's own.

## The report

The patcher checks the whole translation before it encodes a movie, which takes about a minute. When something is wrong, it lists every problem by file and writes no patch:

```text
The translation has 3 problems.

translation.json: 2 problems
  system.save_promt: is no entry of this patch. Check its spelling.
  images.config_text.font: "Tipo de letra de los mensajes" is 310 px wide at the smallest size that is easy to read. The space is 264 px. Shorten it by about 5 letters.

Seen.txt: 1 problem
  scene 415, line 159 (lines.d2705c1:167): "Saltarme la clase y pasar el resto del día paseando por el p…" takes 6 lines. A choice has room for 3. Shorten it by about 93 letters.
```

Each line names the entry, quotes its text and says what to change. `px` means pixels. The number of letters is an estimate, since an `m` is wider than an `i`.

- A line of `Seen.txt` shows its scene, its place in that scene counted from 0, and its ID in `lines`. You can correct it in either file.
- A line with the player's name is measured with a name of 16 wide letters.
- When a file has more than 20 problems, the window shows the first 20. The file `translation-problems.txt` next to the `translation` folder lists all of them.
- A mistake in the format of `translation.json`, such as a missing comma, stops the patcher at once. It names the line and column.
- A scene that can't be read is checked in English. Fixing it can bring up new problems.

## Testing

1. Build the patch and install it as its `README.txt` describes.
2. Start a new game and read a few scenes. Look for wrong letters first.
3. Open the config, the save and load screens, the backlog and the Dangopedia. Press the D-pad right on a red term.
4. Open the manual from the game's page on the Vita's home screen.
5. Watch the opening, an ending and its staff roll.

The patcher can't tell whether a text reads well in its place, so look at everything once.

## Sharing a translation

Share your `translation` folder, not the patch. Players put it in place of the one next to their own patcher, and build the patch from their own games.

- Don't include files of the Steam or Vita game that you haven't changed, such as Steam's own `Seen.txt`.
- Don't share lines that you haven't translated. When you started from Steam's own `Seen.txt`, those lines are Steam's text (see below).
- Don't include the finished patch. It holds the game's own code, music and pictures.
- Add a README with the version of Nagisa that you tested with.

### Leaving out Steam's text

This applies when you started from Steam's own `Seen.txt`. Make a copy of your `translation` folder to share, and change only the copy:

1. Delete `Seen.txt`.
2. Delete the lines of `lines` that you haven't translated. Those are the ones that are still in English.
3. Delete the whole `generated` section, and the comma before it.

The patcher then takes the missing lines from the player's own Steam copy, so the patch is the same. Keep your own folder as it is, since you need it to go on.

### Sharing a translation with a translated Seen.txt

Share the translated `Seen.txt` along with `translation.json`. The names of saves and the glossary come from it too. You may leave out the lines that you haven't edited, and `generated`. The player's patcher fills them in again.

## Known limits

- Trophies stay Japanese.
- A letter's place in the game's font depends on the translation. When a new version of your translation uses other letters, the previews of older saves can show wrong ones until the player saves again.
- `honorific_san` and `honorific_kun` can't be empty, because a blank entry stays English.
- Right-to-left scripts and scripts that join their letters aren't supported.
