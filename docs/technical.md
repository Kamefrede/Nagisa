# Technical notes

These notes record how the patch works and the engine facts it depends on.

## Overview

CLANNAD is a visual novel: scripts show text boxes over still art, with voices and music. The Japanese Vita release (title ID `PCSG00415`) has no English. The Steam release has an English translation, but it runs on a different engine, RealLive. The patch carries Steam's English text and art over to the Vita game.

The Vita game folder holds `eboot.bin`, the game's executable, and archives of scripts, images and fonts. Almost every file in it is encrypted. The patcher reads three inputs: that folder, its licence and the Steam install. It checks every input against a SHA-256 in `crates/patcher/src/known.rs`. Then it runs these steps:

1. Decrypt the Vita files ([PFS decryption](#pfs-decryption)).
2. Pair each Vita message with Steam's English line ([Text](#text)), and rebuild the fonts ([The message font](#the-message-font)).
3. Decrypt the eboot, add new game code to it and sign it again ([The eboot](#the-eboot)).
4. Convert the images and rebuild both movies ([Images and fonts](#images-and-fonts), [The movies](#the-movies)).
5. Repack the archives into `rePatch/PCSG00415` in a temporary folder, and swap that folder in when complete.

[rePatch](https://github.com/dots-tb/rePatch-reDux0) is a Vita plugin that loads files from `ux0:rePatch/<title ID>` in place of the game's own. The output holds `eboot.bin`, the rebuilt `imgscr`, `imgsys` and `imgcg` archives, `op00.mp4`, `ed00.mp4` and the manual pages `sce_sys/manual/001.png` to `026.png`.

Addresses in these notes are virtual addresses in the decrypted eboot, whose code segment ("text") loads at `0x81000000`. The engine is the Vita game's own code. The payload is the patch's new code, written in C under `payload/`.

## The translation folder

The patcher reads its text from a folder called `translation` next to the executable. `crates/translation` loads the folder. Each file in it is optional, and so is the folder:

- `translation.json` holds the text that Nagisa writes itself, and can replace some of Steam's.
- `Seen.txt` is a translated copy of Steam's script (see [The translated script](#the-translated-script)).
- `overrides/` holds pictures and movies that replace Steam's and the game's (see [The overrides folder](#the-overrides-folder)).

A text comes from `translation.json` first, then from the translated `Seen.txt`, then from Steam's English or Nagisa's own. The player's original Steam folder is always needed.

The repo's `translation/translation.json` is Nagisa's own English, and the patcher embeds it. It also defines the IDs, by which the builder's tables name texts. A translator's file may leave an entry out or blank, and that entry stays in English. The patcher prints how many do, unless the file is the repo's own. An unknown ID or token, a backslash or a control character fails the build, and the error names the entry.

| Section | Contents | Used by |
|---|---|---|
| `language` | The name the patcher prints | `crates/patcher/src/main.rs` |
| `characters` | What the characters of the translated `Seen.txt` stand for | `reallive::Item::replace_characters` |
| `system` | The eboot's prompts and labels, and the honorifics added to the player's name | `crates/builder/src/strings.rs` |
| `system.glossary_notice`, `system.name_...` | The notice of a new Dangopedia entry, and the names that `％Ａ` to `％Ｄ` show | `crates/builder/src/payload.rs` |
| `dates` | Month and weekday names, and the form of a save label's date | `crates/builder/src/text/labels.rs` |
| `dates.short_months`, `dates.save_slot` | The month names and the form of a save slot's date | `crates/builder/src/payload.rs` |
| `save_labels` | Save labels that are no date | `crates/builder/src/text/labels.rs` |
| `speakers` | Speaker names, by the English name Steam shows | `crates/builder/src/text/speakers.rs` |
| `lines` | Story lines, by script archive ID in hex and message ID | `crates/builder/src/text/overrides.rs` |
| `glossary` | `term` and `text` of each Dangopedia entry, by the number the page shows | `crates/builder/src/dango.rs` |
| `opening_cards` | The names on the opening's cards | `crates/opening/src/cards.rs` |
| `images` | Text of the redrawn images | `crates/images/src/render.tsv` |
| `manual` | Text of the manual pages | `crates/images/src/render.tsv` |
| `credits` | Headings, roles and characters of the staff rolls | `crates/ending/src/credits.txt` |

The repo's file leaves `save_labels`, `speakers`, `glossary`, `opening_cards`, the notice and the names in `system` blank. They are Steam's text, which never enters the repo.

`lines` may replace any story message, not only those the repo's file lists. An ID that names no story message fails the build. The text can't mark a Dangopedia term, so a term in it doesn't show in red. Reading the message still unlocks the term's entry.

Control codes are written as tokens in braces:

| Token | Where | Meaning |
|---|---|---|
| `{break}` | `system`, `lines`, `images`, `manual` | Line break |
| `{center}` | `system`, `lines` | Centres the line |
| `{click}` | `lines` | Where a partial reveal pauses |
| `{size:156}` | `lines` | Text size in percent |
| `{surname}`, `{given_name}` | `lines` | The player's name |
| `{month}`, `{day}`, `{weekday}` | `dates.label` | The parts of the date |
| `{month}`, `{day}`, `{year}` | `dates.save_slot` | The parts of the date, with the month from `dates.short_months` |
| `{man-em}` | `images`, `manual` | Switches to the style of that name in `styles.tsv`, and `{}` switches back |
| `{@L}` | `images`, `manual` | The button icon of that name in `icons.tsv` |

### The translated script

Fan translations of the Steam release replace its `Seen.txt`. The patch uses such a file only as a source of text. Every message is still matched on Steam's own English, because the [alignment](#alignment)'s cues are tuned to English. Matching a Spanish script directly left 5 messages without a line. The translated line then comes from the same scene and place. So the translated file must keep every scene, line, choice and voice of the original, and as many titles, character names and glossary entries in each scene. `crates/builder/src/text/translated.rs` checks that, and describes the first scenes that differ. Speaker tags may differ, since the patch reads the original's.

`Seen.txt` is Shift-JIS, which has no accented letters. A fan translation stores them as half-width katakana, and replaces Steam's font with one that draws those as the letters. The `characters` section of `translation.json` undoes this, such as `"｢": "é"`. It applies to `Seen.txt` alone. Every other text is plain Unicode.

The translated file also gives the Dangopedia's entries, its notice and the names that `％Ａ` to `％Ｄ` show. Steam's page reads `dangopedia.dbs`, but scene 9820 defines every entry again, for the notice. Those definitions aren't numbered like the database: they hold one more entry in the middle, and one for unknown IDs at the end. So the patch finds each database term in the original scene, and takes the text at the same place of the translated scene. The names come from the `SetLocalName` calls that `crates/builder/src/payload.rs` lists.

The save labels are the exception to `characters`. Steam also shows a `title()` string in the title bar of its window, so fan translations write it as Windows-1252. The patch always reads titles that way, and Steam's English titles are ASCII.

### The overrides folder

`overrides/` replaces pictures and movies that text in `translation.json` can't reach. `crates/patcher/src/overrides.rs` checks the folder before anything slow runs, and reports every problem at once. The player's own Steam files must still match their checksums.

| File | Replaces |
|---|---|
| `g00/<name>.png` or `g00/<name>.g00` | Steam's `g00/<name>.g00`, wherever the patch reads it |
| `op00.mp4` | The whole opening, with its lyrics and name cards |
| `ed00.mp4` | The whole ending movie, with its lyrics, title cards and credits |

Any other file or folder is an error, except the ones operating systems leave behind, such as `.DS_Store`, `Thumbs.db` and `desktop.ini`.

A picture must:

- Have the name of a g00 that the patch reads, with the same capitals. Those are the images of [the image map](#the-image-map), the [Dangopedia page](#dangopedia)'s art, and the CGs and lyrics of [the ending](#the-ending). `crates/patcher/src/known.rs` lists them.
- Have the size of Steam's picture.
- Be there once, as `.png` or as `.g00`.
- Keep Steam's regions, when it is a `.g00` for the Dangopedia page. The patch reads that page's buttons and tabs region by region. A PNG takes the places of Steam's regions.
- Be a `.g00` for `MN_DANGO_HL_TERMS` and `MN_DANGO_NOTIF`. Their ticked and unticked states sit in the same place, so one PNG can't hold both.

The patch doesn't show every part of every picture. For a full-screen narration (`FGMS*`), it reads columns 128 to 1151 and rows 118 to 842. For a date card (`SCLA*`, `SCLB*`), it reads rows 8 to 71.

#### Pictures that are cut

Six pictures hold lines too long for the Vita's image. The patch cuts them at a gap between two words and stacks the pieces. A replacement must have its own gap at the same place. Columns and rows count from 0 at the top left.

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

`SZZD20` is a poem of six lines, and its stacked version reads only the columns listed. Ink outside them would vanish, so it is an error too. A pixel counts as ink from an alpha of 32, so a faint glow may cross a cut. The titles of the Illusionary World (`SFWEC*`) and `SPAPA00` and `SPAPA10` are also read in strips. Those strips are the frames of a fade, one above the other, so no column is cut.

#### Replaced movies

A replaced movie is used whole. The patch draws no lyrics, name cards or credits on it. The in-game staff rolls are images, so they stay Nagisa's.

- The file must be a video that the bundled FFmpeg decodes, such as H.264 or HEVC. AV1 isn't.
- Its length must be within a second of the original's: 152.4 s for `op00.mp4` and 282.0 s for `ed00.mp4`. A shorter movie holds its last frame, and a longer one is trimmed.
- Its shape must be close to 16:9 or 960×544, between 1.73 and 1.81. The picture is stretched to 960×544, which is under 1% for 16:9.
- Any frame rate becomes 30000/1001, by repeating or dropping frames, with 4,566 and 8,452 frames.
- Its sound is ignored, and the patcher says so. The game's own track is copied, as in [the opening](#the-opening).

The colours are converted to BT.709 limited range from the matrix and range that the file names. A file that names no matrix is read as BT.709, because both games' movies are, while FFmpeg would assume BT.601. Transfer curves and primaries aren't converted. The encode uses the opening's x264 settings.

## File formats

The patch reads and rewrites the Vita's own file formats, and reads Steam's.

### Archives

Every changed script, image and font goes back into an archive, so the patch must place it where the engine looks. A `.tbl` index and its `NN.pak` data files hold every asset. The `tblpak` crate documents the layout. Entries carry no names, only a 28-bit ID.

The ID is a hash of the asset path, computed at `0x810371f0` (`tblpak::path_id`). The engine upper-cases ASCII, reads `\` as `/` and keeps Shift-JIS characters as they are. Shift-JIS is the Japanese text encoding the engine uses throughout, with one or two bytes per character. The engine then runs a reflected CRC-32 from a seed of `0xFF`, without the final inversion, and keeps 28 bits. The seed is the `0xFF` field of every index header. Script and image paths use the names of Steam's scenes (RealLive scripts) and `.g00` images, such as `SYSCGVITA/backlog.pt2`. New assets, such as the art of the Dangopedia page, go in under paths of their own. Dangopedia is Steam's glossary of in-story terms, which the patch adds to the Vita.

The game loads its fonts from `imgsys`. The loose `.fnt` and `.pro` files in the app folder are never read. Many `imgsys` images are leftovers from Rewrite, another game by CLANNAD's developer Key, and are never shown.

### Scripts

The English text goes into the Vita's scripts, so the patch decodes and re-encodes them. A `.psb` is one script, compiled to a big-endian bytecode for a stack machine. The `psb` crate decodes and re-encodes it.

| Offset | Field |
|---|---|
| `+0x08` | Read-flag base: the global index of message 0's read flag, the saved bit that marks a message as seen. Always 128-aligned, never overlapping another script's range |
| `+0x0C` | Message count |
| `0x10` | 256 entry points, code offsets from `0x418`, 0 when unused |
| `0x418` | Code |

Tokens are `F0` literals (integer, Shift-JIS string or variable reference), `F1 0004 <id>` message markers and one-byte opcodes. Only three things hold code offsets: entry points, `<int> 0D` (goto) and `<int> A3` (branch when false). Each target lands on an `A4` opcode. So the `psb` crate turns the offsets into labels and recomputes them on writing, and text can grow freely.

The patch relies on these shapes:

| Shape | Tokens |
|---|---|
| Message | `F1[id] 'text' 'speaker' #id #1 10 11 12 #0 14`. Opcode `10` shows it and pops `#id`. Its read flag is the header base plus `#id` |
| Voice | `#0 'v/<id>' #0 38`, directly before the message's `F1` |
| Several speakers | `... #id #1 10 'text2' 'speaker2' #id2 #2 10 ...`. The engine joins the speakers on one plate, the name tab above the message window |
| Choice | `F1[id] 'option' #n 'option' #n ... #count #1 #var 1F`, then compares on `var`. Option index is option ID minus choice ID |
| Calls | `09` calls a scene by name (`'seenNNNN' 09`), `0E` enters one through an entry point index, and `0A` returns |
| Save label | A string, then `01`. The engine stores it in the save slot |
| Native event | `#<id> #0 4B` starts an event task, a routine built into the eboot, such as event 1 (`Event_PmfMovie`) or the staff rolls 19 to 21 |
| Partial reveal | `#k #id 1C`, see [Partial reveals](#partial-reveals) |

The layout routine parses the text escapes (see [Word wrap](#word-wrap)). `\N` breaks a line, `\f` marks a click point (where the player presses to continue), `\s<pct>` sets the size (`\s0` resets it), `\c` centres and `\e`/`\E<n>` add a space. `\b` and `\i` toggle flags with no visible effect, so a pair of either renders as nothing. There is no colour escape. The protagonist's names are the placeholders `＊Ａ` (surname) and `＊Ｂ` (given name), and `％Ａ` to `％Ｆ` name other characters.

The four developer test scripts (`TEST_SCRIPTS` in `crates/builder/src/text/align.rs`) stay Japanese.

### PT2 images

Images with Japanese text must be redrawn, so the patch writes the Vita's image format, PT2. The `pt2` crate documents the header and both codecs. Two engine facts matter beyond it:

- The engine reads the pixel format from header byte `0x0A` alone. Changing that byte turns a paletted image into RGBA while the palette block stays. The rendered images rely on this.
- The engine draws a texture at its own size from a fixed top-left corner. A wider texture grows to the right without re-centring. So converted images keep their dimensions, and long lines are stacked instead.

The tiled LZSS formats (`0x01`, `0x02`) appear only in the Rewrite leftovers.

### Font files

The English needs more Latin letters per line than the Japanese fonts fit, so the patch rebuilds them. A `.fnt` holds a sorted code table and two 4 bpp bitmaps per code, fill and shadow. A `.pro` holds three bytes per code slot: a signed left bearing, a downward offset (0 to 2) and an advance. The left bearing is the blank space before the glyph. The pen, the drawing position, steps by left plus advance after each glyph.

A single-byte Shift-JIS code is its own `.pro` slot. A double-byte code maps to slot `0x100 + lead_index * 188 + trail_index`:

- `lead_index` is `lead - 0x81` below `0xA0`, else `lead - 0xC1`.
- `trail_index` is `trail - 0x40` below `0x7F`, else `trail - 0x41`.

The engine loads fonts at `0x8104E7E4`. Config item 8 picks one of four slots (`gothp`, `mgothp`, `minp`, `mdnp`), and the size 32 is hard-coded. The engine also loads `merged.pro` (`imgsys` `8f0523c`), whose advances are the widest of the four slots. The 16 and 18 px fonts in `imgsys` were never seen in use.

### Steam files

Steam's scripts supply the English, so the patch reads them. Steam packs every scene into `Seen.txt`. `crates/reallive` follows libreallive, the parser in [rlvm](https://github.com/eglaysher/rlvm), an open-source RealLive engine. Some RealLive games add a second-level XOR key to their scenes, and CLANNAD has none.

Command names below follow rlvm. `farcall_with` calls an entry point of another scene with arguments, and `koe` is Steam's voice number. The [alignment](#alignment) depends on these facts:

- A line is the text between two clicks (`pause`, `page`, `par`) or a page change (`msgHide`, `msgClear` and their `All` forms).
- Sized text is wrapped in `FontSize`. Steam computes the size with a `goto_unless` over one assignment. So a forward `goto` over code that shows nothing must not end the line.
- The voice is `farcall_with(9600, 0, koe, ...)` right before the line's text. The speaker is a `【name】` prefix in Japanese, the same string the Vita uses.
- Scene 9820 prints names: 41 surname, 42 given name, 45 and 46 other names, 47 and 48 forms of address. `farcall_with(9820, 3, "term")` and `(9820, 4, entry)` mark a Dangopedia term.
- `#NAMAE` in `Gameexe.ini`, Steam's engine configuration, pairs each Japanese speaker with its English. `dat/dangopedia.dbs` is a RealLive database under dword XOR keys (see `crates/reallive/src/dbs.rs`).

## PFS decryption

The patcher can read no game file until it removes PFS, the Vita's per-file encryption. A game copied as it is from `ux0:app`, the memory card's game folder, still carries PFS. PFS has several kinds. An installed game uses the read-only gamedata kind, with `sce_pfs/unicv.db` file tables of version 2. Its key slot 0 selects `CONTRACT_KEY0`, the fixed key in step 1. `crates/pfs` implements this kind from motoharu-gosuto's [psvpfstools](https://github.com/motoharu-gosuto/psvpfstools) and cretz's [vitaslop](https://github.com/cretz/vitaslop).

To decrypt one file:

1. Take the klicensee, the game's content key, from bytes `0x50..0x60` of the 512-byte licence. The licence is the game's `work.bin`, or the `.rif` that the [NoNpDrm](https://github.com/TheOfficialFloW/NoNpDrm) plugin writes. pkgj 0.56 and older wrote a 1024-byte `work.bin`: the licence followed by 512 leftover bytes, which the patcher ignores. Decrypt the klicensee with AES-128-ECB under the public `CONTRACT_KEY0` to get the sector key. On a Vita, the secure processor does this step.
2. Find the file's `SCEIFTBL` table in `unicv.db`. Tables start on 0x400-byte pages. The sector size is at `+0x18` and a 20-byte seed at `+0x34`.
3. Take the first 16 bytes of `HMAC-SHA1(HMAC_KEY0, seed)` as the IV mask.
4. Decrypt each sector with AES-128-CBC, where `IV = LE64(sector byte offset) XOR mask`.
5. XOR trailing bytes after the last whole block with the encryption of the last whole ciphertext block. For a sector under 16 bytes, use the encryption of the IV.

The seed doubles as the lookup key. For ordinary files it is the first 20 bytes of the plaintext's SHA-256, which `known.rs` already holds. The packager hashed signed files in another state, so `eboot.bin` needs its seed as its own constant, `EBOOT_SEED`.

The patcher skips the `files.db` names, the per-sector HMACs and `sealedkey`, because it checks each plaintext's SHA-256 instead. Only the licence depends on the console. A store licence wraps the klicensee with console keys. So the patcher needs a NoNpDrm licence: its `.rif`, or the `work.bin` of a game installed from a NoNpDrm dump. `param.sfo` is stored unencrypted.

## The eboot

The English needs new game code, so the patch decrypts the eboot, grows it and signs it again.

### Decryption and signing

A SELF is Sony's signed and encrypted wrapper around an ELF executable, and NPDRM marks the kind store games use. The retail `eboot.bin` is an NPDRM SELF of key revision 5, with encrypted, zlib-compressed segments. `crates/eboot/src/decrypt.rs` ports `decrypt_fself` from [Vita3K](https://vita3k.org), the open-source Vita emulator. The klicensee, AES-CBC-decrypted under the NPDRM key, unlocks the metadata. The metadata's key vault gives each segment's AES-CTR key and IV. The "Open decrypted" mode of VitaShell, the Vita file manager, removes only PFS, so the eboot inside stays encrypted.

A hacked Vita also runs a fake SELF (FSELF), one with no encryption and no valid Sony signature. `crates/eboot/src/fself.rs` ports vita-toolchain's `vita-make-fself -c -a 0x210000101cce019f`. The `-a` value is the game's own authority ID, the ID that sets a program's permissions. The segments are compressed and unencrypted. rePatch loads the result with the game's permissions and needs no `self_auth.bin`. Byte-for-byte equality with the tool needs stock zlib, so `libz-sys` builds it statically.

### Growing the ELF

The payload must live inside the executable, so the patch makes room for it there. The decrypted ELF is `ET_SCE_RELEXEC`, Sony's relocatable executable type, with no section headers:

| Header | Type | Address | Size |
|---|---|---|---|
| 0 | LOAD, text, R X | `0x81000000` | `0xc6ff4` |
| 1 | LOAD, data, RW | `0x810c7000` | `0x3074` in the file, `0x1e0c4` in memory |
| 2, 3 | `SCE_RELA` | | |
| 4 | `SCE_VERSION` | | |

`e_entry` gives `module_info` as an offset into text. A relocation is an entry that tells the loader to patch an address into the code or data at load time. Every SCE relocation names a segment and an offset in it, never a `p_vaddr`. The loader computes `S + A - P` from the segment's load base. So a segment can move to a new address with only its program header changed.

The patch grows text and moves data:

1. `payload/payload.bin`, linked for `0x810c7000`, goes at the text end rounded up to 16.
2. Data moves up to the next page above the new text end, and its relocations follow it. 4 KiB of BSS (zero-filled memory) for the payload's state is appended to data at offset `0x1e0d0`.
3. Call sites become Thumb BLs into the payload. BL is the ARM call instruction, and Thumb is the compact instruction encoding the engine uses. The patch first checks that each site still calls the expected function.
4. Later appends to text hold the moved strings, the Dangopedia data and the payload's own texts.

Engine and payload share one segment, so their calls are plain PC-relative branches. A new LOAD segment would need a relocation for every branch across segments. A Thumb BL reaches only ±16 MiB, and nothing guarantees that distance between segments. Vita3K also ignores `R_ARM_THM_JUMP24`, and the branch relocations of a new segment need the -4 PC bias in their addends.

To move an object, `Elf::retarget` rewrites the relocation entries that point at it. `MOVW`/`MOVT` is the ARM instruction pair that loads a 32-bit constant. The loader writes relocated words and `MOVW`/`MOVT` immediates from the entries, not from the file's bytes. The eboot uses relocation formats 0 and 1 only. Format 1's 22-bit addend covers all of text.

Living in text constrains the payload:

- It has no `.data`, `.bss` or GOT (global offset table), and the linker script fails the link otherwise. Read-only tables must be arrays, not pointer tables, since `.data.rel.ro` is dropped.
- It is built with `-fno-builtin` and linked with `--no-undefined`. `__aeabi_idiv` is the engine's own `0x8109dba0`, because the Cortex-A9 has no divide instruction.
- Import stubs are ARM code, so the payload calls them with BLX.
- `payload/entry.S` starts with fixed entry points, so call-site targets don't move when the C changes.

### Payload state

The payload needs memory of its own, and settings that survive a save. It finds its BSS through the engine globals `G`, which sit at data offset `0x3f30`. It decodes the relocated `MOVW`/`MOVT` pair at `0x81029f18`, which the loader filled with `G`'s address. The state is at `G - 0x3f30 + 0x1e0d0`, wherever data loads.

Settings that must persist live in the engine's global variable bank, at `[[context + 0x325c] + 0x1c]`. The system save, one file shared by all save slots, exports the whole array (`0x81022814`). So the array holds across save slots. Scripts can reach only ints below 3072 (check at `0x81023d68`). From int 3072 on, the array holds one read flag per message. Importing a system save ORs the read flags in and copies the rest.

Variables 3000 to 3012 are free. The engine touches only 3000 to 3003, through the name accessors, and no script uses any of them. `payload/payload.h` assigns them:

| Variables | Use |
|---|---|
| 3000 to 3007 | The two names, 16 bytes each. 3000 to 3003 are the engine's own first 8 bytes |
| 3008 | Term colouring off |
| 3009 | Dangopedia notices off |
| 3010 to 3012 | One bit per Dangopedia entry looked at |

All start at 0, so a save from before the patch reads as the defaults.

### Hooks

A hook is an engine call site the patch redirects into the payload. The Entry column is the offset of each entry point from the payload's start, as `payload/entry.S` lays them out.

| Entry | Engine site | Payload |
|---|---|---|
| +0 | The 8 calls to `layout_text` `0x8103a25a` | Word wrap, plate and name fitting, save preview, term marks |
| +4 | `0x8105d03e`, in the speaker setter `0x8105d018` | `hook_plate`, with three rewritten argument moves |
| +8 | `0x8106033c`, `0x8106037e`, `0x810644e8` | `substitute`, replacing the name expansion `0x8108fd24` |
| +12 to +28 | Name setters, getters and the character check | 16-letter names |
| +32 | The name screen's two text sprite calls | Name box fitting |
| +36 | `0x8105cf50`, the window's set-message call | Term colour |
| +40 | `0x81029f7c`, the message-wait input poll | The Dangopedia page |
| +44 | | A word holding the Dangopedia data's offset from itself |
| +48 | `0x8101afe4`, the save slot's `sprintf` | The time stamp |
| +52 | | A word holding the offset of the payload's own texts from itself |
| +56 | A B.W detour at the start of opcode 14 (`0x8102df42`) | Split messages' voice carry |
| +60 | `0x8102cf84`, opcode 11's voice check | No voice replay on a later box |
| +64 | `0x8105cf42`, the window's name expansion | A 1 KiB buffer instead of 256 bytes |
| +68 | The choice vtable's update entry at `0x810c4984` | Taller choice buttons |
| +72, +76 | The Config buttons tab's read and write | The D-pad right row |

`crates/builder/src/eboot.rs` lists the byte rewrites. Each is checked against the retail bytes first.

### Word wrap

The engine breaks a line at any glyph, even mid-word, so English needs word wrap. `layout_text(params, sjis, out)` at `0x8103a25a` lays out every text the engine draws. It turns each glyph into a record, then positions the records. It reads these parameters:

| Offset | Meaning |
|---|---|
| `+0x08` | Default size, 32. `\s<pct>` scales it, truncated to whole pixels |
| `+0x10` | Maximum line width, 848 for the message window |
| `+0x1c` | Gap between lines, 9. The pitch is the size plus the gap |
| `+0x28` | The font that draws: the chosen slot's `.pro` |
| `+0x2c` | The font that measures: `merged.pro` |

A glyph is `(advance + left) * size / 32` pixels wide, truncated per glyph. Two pens run side by side. When the measure pen passes `+0x10` (`0x8103af0e`), the line breaks before that glyph, mid-word. A line that broke on its own is then justified to the box width when its slack is small. So `merged.pro` sets where lines break, and the slot's `.pro` sets the spacing. `crates/builder/src/fonts.rs` therefore gives `merged.pro` the widest pen step of the four rebuilt slots.

The output object lists 10-byte glyphs at `+0x08`/`+0x0c`, each with its line index. The line count is at `+0x50` and the widest line at `+0x54`. A glyph before an explicit break carries flag `0x04`, and breaks the routine makes alone lack it. There is no line limit. The window shows 3 lines and draws a 4th below the screen.

The hook lays the text out and finds the first break without that flag. It turns the last space before the break into `\N` and lays out again, up to 32 times. It never measures text itself, so it follows any font, size and name. Lines ending in `\N` are never justified. `crates/builder/src/wrap.rs` simulates the same steps at build time. It leaves out a 1 px step between some character classes and the look-back for characters that may not start a line. Plain English hits neither.

The hook redirects all 8 callers:

| Call site | Role |
|---|---|
| `0x8104e168` | The text sprite `0x8104e0f8`: message window, plate, dialogs and other single strings |
| `0x8100ba72` | Backlog entries |
| `0x81029536`, `...95c6`, `...965a`, `...97c4` | The save routine `0x81029430`, which builds a slot's `【speaker】text` preview |
| `0x8102ce0c`, `0x8102d6b8` | Functions that also build voice paths |

In the window, the first glyph cell is at (54, 426), the pitch is 41 px and the 3rd line's cell top is at 508. The click-wait icon circles at about x 872 to 902 on the 3rd line. So the hook lays the window's 3rd line out alone in 816 px and breaks it earlier when needed. It recognises the window by the text sprite's return address, `0x8104e16c`, and the 848 px width. The window has 12 px to spare above its first line.

The same hook fits other text:

- `hook_plate` prefixes the speaker with `\b\b`. The layout hook strips the tag and shrinks the name with `\s` until it fits 270 px of the 284 px tab, down to 36 %. Shrunk glyphs move down by half the size difference to stay centred.
- Name boxes are tagged `\i\i` and fitted to 136 px, down to 25 %.
- The save and load screens draw a slot's text at width 701 (`0x810b3120`), clipped after 3 lines. The save routine laid the message out at width 960 with no fonts, so every glyph measured 32 px and the preview carried a break every 30 glyphs. Rewriting that width to `0x8000` at `0x81029462` removes those breaks. The hook ends a longer preview's 3rd line with `...` and fits the speaker row into 456 px.
- The engine joins simultaneous speakers with the string at `0x810b4550`, which becomes ` & ` as in Steam. Its smallest consumer is a 40-byte stack buffer, so a joined plate must stay under 40 bytes. `crates/builder/src/wrap/plate.rs` checks this.

### Name entry

The player names the protagonist, and the patch lets that name be English and up to 16 letters long. The name screen (`AdvtaskNameExec`, constructor `0x81066a04`) opens the system IME, the Vita's on-screen keyboard, through `sceImeDialogInit`, set up at `0x810511f6`. The patch sets its language to English (`0x81051268`), its type to basic Latin (`0x8105128e`) and its maximum length to 16 (`0x81067940`, `0x81067a7a`). Vita3K ignores language and type and takes the PC keyboard. The result converts from UTF-16 code by code, so ASCII stays single bytes.

The engine stores 8 bytes per name in variables 3000 to 3003. The payload's setters and getters add bytes 8 to 15 in 3004 to 3007. The engine's reset and default checks still touch only the first 8 bytes, which stays correct because the English defaults end inside them.

The engine's name expansion `0x8108fd24` has an overflow bug. After each bounded copy, it advances by the source's `strlen`, not by what it copied. Once a name is cut short, the remaining room wraps to about 65,000, and later copies smash the stack. Japanese names never reach it. The payload's `substitute` replaces the function. It also fills `％Ａ` to `％Ｆ`, which the engine builds in Japanese from `mov` immediates, with the values Steam sets through `SetLocalName`.

The builder supplies those values, the honorifics, the save slot's date and the Dangopedia's notice as data after the payload (`struct texts` in `payload/payload.h`). The payload cuts a text that outgrows its buffer, so the build fails first:

- A name may take 31 bytes, because some callers of `substitute` have a 32-byte buffer. An honorific may take 15, after a 16-letter name.
- The date may be 182 px wide, because the message preview starts right of it. Its buffer holds 128 bytes on the stack of `0x8101ad9a`.
- The notice may be 794 px wide, which ends it before the screen's edge.

Other name facts:

- The speaker setter expanded into 32 bytes. `hook_plate` expands into 128.
- The character check `0x81066e6c` rejected every single-byte character. The payload accepts ASCII letters and digits.
- The voice-off rule (`0x810906b8`) compares the names with the default strings, folding case. Rewriting the defaults to English keeps it working.
- The four clash tables (`0x810bc4c4`, `0x810bc6e4`, `0x810bc904`, `0x810bcba4`, 16-byte slots) end at the first empty slot. The builder fills them from Steam scene 9034's romanised list at patch time.

### Choices

The story's choices lay their options out at width 960, so long English widened every button past the screen. The patch caps that width at 472 (`0x8105d94e`), which keeps the art's 665 px buttons. The engine still places each button 64 px tall and 72 px below the last, in its layout (`0x8105dc16`) and twice in its per-frame update (`0x8105dfa0`). The hook replaces the update in the choice vtable. It runs the original, moves buttons down by the extra height above them, and draws tall buttons from cells added to `selframe2`. The hit test maps touches back onto the engine's one-line buttons. `payload/choice.c` and `crates/images/src/choice.rs` hold the details.

### Dangopedia

The Dangopedia page shows Steam's glossary over the scene, opened on a red term of the current message. The engine draws a retained scene of sprites, so the payload never touches GXM, the Vita's graphics API. The page relies on these facts:

- Terms are coloured per glyph through the text sprite's vtable `+24`, since no colour escape exists. The red is Steam's `#COLOR_TABLE.001`, `255,100,100`.
- Glyphs come from an LRU atlas, a shared texture of recently drawn glyphs. Text drawn outside the script step needs `0x8104e3a8(renderer)` to upload dirty pages, or new glyphs stay blank.
- The builder wraps each term as `\D<entry>;term\D;`. The layout hook strips the marks before every layout and records glyph ranges.
- During a message, every face button, shoulder button, Start and Select is bound. Only the D-pad's left and right and the right stick are free. The Config's "D-pad right" row reads and writes the button bindings, so the hooks make "bound to nothing" mean Dangopedia.
- The page takes the place of the message-wait poll, so the message neither advances nor reacts. The ADV system, the engine's story runner, copies one front-touch event per frame to `sys + 0x36ec`: kind (1 press, 3 release), then x and y.

The page also reads engine state:

- Bit `0x40` at window `+16` is set while a message types, and the page opens only when it is clear. Glyph visibility lives in each glyph's vertex colour, so closing the page restores every glyph's alpha.
- Bit `0x100` of the ADV flags at `sys + 0x3848` is set in the frame a system menu, backlog or quick save takes over. Bits `0x3c` are auto and skip.
- `0x810421fe(sprite, image, left, top, right, bottom, mode, x, y)` takes the image's corners, not a size.

An entry unlocks once any message carrying its term is read. Read flags already live in the global save, so unlocks need no new storage. `Report::unlocks` in `crates/builder/src/text/insert.rs` lists each entry's flags as the script's read-flag base plus the message ID. The engine sets a flag when the player leaves the message, one click later than it shows.

The entry data is appended to text after the payload. The word at payload `+44` holds its offset, so the payload finds it PC-relative.

### Dates and labels

Each save slot shows a label and a time stamp, and both need English. A script sets the save label with a string and opcode `01`. The builder writes dates as `April 14 (Mon.)`, from the `dates` section of `translation.json`. Other labels come from its `save_labels` section, or else from the Steam `title()` call that `crates/builder/src/text/labels.rs` names. A label may be at most 215 px wide, because the speaker row starts left of it. The slot's time stamp is a `sprintf` with a year-first format at `0x8101afe4`. `format_save_date` takes the same arguments and writes `Dec 9, 2026`, in the form that `dates.save_slot` gives.

### System strings

Menus and prompts draw Japanese strings stored in the eboot, so the patch replaces those too. `crates/builder/src/strings.rs` lists the eboot's player-facing strings by address and room. Their text is in the `system` section of `translation.json`. A scan of text and data for Shift-JIS runs found them, and the relocations gave each run's references. A UTF-8 scan found the three save data titles. Text that fits its room is written in place. Longer text moves after the payload, and `retarget` repoints its references.

These facts make the move safe:

- No string reaches a Sony dialog. `sceSaveDataDialogInit` uses system messages, which the system writes. Every prompt is the engine's own dialog, drawn from Shift-JIS by the text sprite, so word wrap covers it. `\c` centres each wrapped line.
- The dialog constructor `0x81016f26` copies its message with `strlen` and `malloc`, so moved strings have no length limit.
- Fixed-length copies exist only for the skip line (43 bytes) and the save data titles, so the build fails when a translation of those outgrows its room.
- The line-break rule tables at `0x810b4b74` to `0x810b4ccc`, the speaker brackets and debug labels from another Key title stay as they are.

## Text

### Alignment

Steam and the Vita split the story into different scripts and messages, so the patch must find each message's English. `crates/builder/src/text/align.rs` gives every Vita message Steam's English line for the same moment. 99.7 % of Vita messages get a Steam line. The rest are in developer scripts, or exist only on the Vita and take their English from the `lines` section of `translation.json`.

Voices are the anchors. A Vita voice `v/<C><R><sss><kkkk>[A]` plays Steam koe `(R - 'A') * 10^8 + sss * 10^5 + kkkk * 10`, plus 1 for the `A` suffix. About 43,000 messages share a voice with their Steam line.

The alignment runs per script:

1. Each script's candidates are the scenes its voices hit, laid end to end. The longest late-game scenes span several Vita scripts, and some scripts take lines from up to five scenes.
2. An unvoiced script takes the three scenes with the most similar speaker profile, and keeps the one that aligns best.
3. One dynamic-programming alignment pairs each Vita message with 1 to 8 consecutive Steam lines, matching the Vita's `\f` and `\N` joins. A shared voice scores high, and different voices are forbidden. Speakers, skips and jumps adjust the score.
4. Cues (`crates/builder/src/text/cues.rs`) score about twice their log-likelihood ratio, measured on voice-matched pairs against the same pairs shifted by one. They cover a leading ellipsis, a final `?` or `!`, thought parentheses, `#NAMAE` names and the length ratio. Cues decide where the Vita and Steam line counts differ.
5. A clean-up pass fixes known patterns. The Vita voices two forms of address as two messages behind a branch, where Steam has one line with a name call, so the unmatched message takes its sibling's line. A voice Steam folded into the next line moves to the Vita message with its speaker. Repeated lines take the Steam line most often matched to the same text.

With every second Vita voice hidden, the alignment put 99.2 % of the hidden lines back on their own Steam line.

### Insertion

Steam lines carry RealLive markup, so the patch converts them to the Vita's escapes before it writes them into the scripts. `crates/builder/src/text/english.rs` converts Steam lines. Name calls become the Vita's placeholders again, so the player's names apply at run time. Steam's in-line clicks become `\f` and its breaks `\N`. Effect calls are dropped, because the Vita script plays its own effects. Several Steam lines in one message join with ` \f`, or with `\N` when the Vita message breaks lines that way.

The conversion rests on these facts:

- Steam's text has no quotation marks, since the plate marks the speaker. The Vita's `「」` go with the Japanese.
- Text stays Unicode until `crates/builder/src/charset.rs` encodes it, which is the one place that picks codes (see [Letters Shift-JIS lacks](#letters-shift-jis-lacks)).
- Steam's `FontSize` switches mark where a size applies, but Steam computes the size at run time. So a message sized throughout takes the Vita's `\s` size, and a part-sized one takes Steam's places with the Vita's sizes.
- Speakers go through `#NAMAE`, then through the `speakers` section of `translation.json`. Combined speakers map as a whole first, then part by part.
- The `lines` section of the repo's `translation.json` holds English for messages without a Steam line. Most are the extra parts of messages several characters say at once, which Steam narrates instead. Others are kicks that Steam plays as an effect, so the alignment pairs them with the narration that follows.
- Line `f543ae7:1268` is the store error that ends its script. The alignment pairs it with Steam 6800:1269, which the script before it already shows.
- `crates/builder/src/text/overrides.tsv` names a Steam line, as `@scene:item`, for messages the alignment can't pair or pairs one off. So Steam's text never enters the repo.

### Split messages

The English sometimes needs a 4th line, especially with 16-letter names. `crates/builder/src/split.rs` splits such a message into boxes at build time. Every box must fit 3 lines for every pair of name lengths from 1 to 16 letters of the widest letter, and for every `％` value. The build fails otherwise.

A later box is a message of its own, inserted after the first:

```text
F1 00 04 <id>    'box 1' 'speaker' #id  #1 10 11 12 #0 14
F1 00 05 <id1> A4 'box 2' 'speaker' #id1 #1 10 11 12 #0 14
```

The engine's `F1` handler (`0x81023b2a`) reads the ID at `+3`, and the VM skips a token by its length. So the extra `A4` byte never runs, and if it ran, the jump-target opcode does nothing. The payload recognises a continuation by that 5-byte length.

Read flags come free. Each script's range is 128-aligned, so most scripts have spare bits after their message count, which no vanilla message sets. A new box takes the next ID, and the count rises by one. A script without spare bits uses IDs inside its count that no message uses. No table in the eboot changes, and old saves keep the new bits clear.

The voice plays from box 1 only. Two hooks carry it:

- Opcode 14 fades the voice and clears its name when a box ends. The detour keeps both when a continuation follows. A save on box 2 then holds the voice name, and loading it replays the voice.
- Opcode 11 plays the stored voice when the channel is idle and the box is unread, or in auto mode. Its voice check reports a busy channel once after a carried box, so a finished voice doesn't start again.

The window's name expansion gets a 1 KiB buffer, but every message stays within 255 bytes after expansion. The backlog's expansions (`0x8106037e`, `0x810644e8`) still copy into 256-byte buffers of unknown callers. The golden test asserts the limit.

### Partial reveals

Some messages show their text in steps, with a wait between steps. The English must pause at the same moments, in places that read naturally:

```text
F1[id] 'text' 'speaker' #id #1 10  #0 #x 1C  <wait>  #1 #x 1C  <wait> ...  12 #0 14
```

A wait is `12` (a click), `#1 #ms 0F` (a timer), `#1 #ms #0 3B` (a point in the voice) or `#1 #ms #0 40`. The engine behaves like this:

- `#k #x 1C` shows segment k: the glyphs between the text's k-th and (k+1)-th `\f`. `#-1` shows the whole text.
- The ID operand does nothing. The handler (`0x8102353a`, then `0x8102d0f8`) overwrites it before use, and read flags come from `10`.
- The segments come from the click points of the window's current layout (`out + 0x34`), so they follow word wrap and names.
- A segment past the last `\f` shows only the first glyph. A segment the script never names never shows.
- `\f` pauses only through `1C`. In a plain message the text types out in one go.

The Japanese always has one `\f` fewer than its segments. When the English has as many pauses, it keeps them in order. Otherwise `crates/builder/src/text/reveal.rs` moves the English's `\f` to places it already pauses near the Japanese segment ends. A dynamic program picks one natural pause per segment end, such as a click, a sentence end or a comma. When nothing fits, the message shows whole: the first `1C` takes `#-1`, and the other `1C` go with the click before each.

## Images and fonts

Images with Japanese text take Steam's English art where it exists. The patch redraws the rest with English text.

### The image map

`crates/images/src/map.tsv` pairs each Vita image that has Steam English art with its g00 and rectangles. The flow test checks the map against the inventory in `research/image-inventory.tsv`.

The conversion starts from the original pixels. Each region clears its target rectangle and fills it with the resampled source. Pixels outside every target stay as they were, and the flow test enforces this. A source rectangle may reach past the g00 canvas, which reads as transparent. So one region sets both scale and placement and still covers every Japanese pixel. The resample is Lanczos3 in premultiplied alpha, bit-exact with Pillow. Output is lossless LZW with the original's filter.

Most image families scale by 0.75, Steam's 1280×960 against the Vita's layouts. Long lines that came out too small are split at a word gap and stacked, because the engine doesn't re-centre a wider texture. Images whose Steam art doesn't fit the Vita layout are rendered instead.

### Rendered images

`crates/images/src/render.tsv` and `styles.tsv` describe every rendered image and manual page as steps. Erase steps rebuild the background under the Japanese, and text steps lay out the English that an ID names in `translation.json`. A `@seen:<scene>:<item>` text is read from the translated `Seen.txt`, or else the player's, at build time, so Steam's text never enters the repo.

The manual's button icons are cut from the player's own pages at build time, and `icons.tsv` holds only their positions. They join the text's mask, so they take the text's colour. Manual pages are written back as 8-bit PNGs on each page's own palette. rePatch can replace manual pages but not delete them, so all 26 ship.

### The message font

`crates/builder/src/fonts.rs` draws Literata at 28 px per em into all four slots and rebuilds `merged.pro`. The size follows capacity. Steam's window holds 3 lines of 60 characters, so the Vita's 848 px lines must too. The Japanese font's own Latin fits about 56.

`crates/font/src/raster.rs` follows the engine's drawing:

- The pen steps by `left + advance`. So the stored advance is the font's advance minus `left`, or each bearing counts twice.
- The baseline sits on row 25, not the originals' 28. Otherwise the screen's bottom edge cuts off Literata's descenders on the 3rd line.
- Fill and shadow layers draw at alpha level/15, white for the fill and black for the shadow. The engine adds no tint, so the shadow's strength lives in the `.fnt` alone.

### Letters Shift-JIS lacks

The engine reads the bytes `0xA1` to `0xDF` as single characters, half-width katakana. No Latin text needs those 63 codes, so accented letters take them. `font::charmap` fixes 15 of the codes, such as `é`. A translation's other letters take the 48 free ones, in the order the builder meets the letters. That covers `¿`, `ó` or `É`. The builder encodes every text first and then draws the font, so the font holds exactly the letters the translation uses. One letter too many fails the build, as does one that Literata lacks. The error names the letter and the first text that uses it.

- Shift-JIS has Greek and Cyrillic as double-byte characters. They keep the game's full-width Japanese glyphs, so a translation into those scripts needs more work.
- Most accented capitals reach a row or two above the 32 px cell, and a `.pro` offset only moves a cell down. `crates/font/src/raster.rs` squashes such a letter onto the baseline until it fits.
- The engine's table of characters that may not start a line (`0x810b4b74`) holds `0xA1`, `0xA3`, `0xA4`, `0xA5`, `0xB0`, `0xDE` and `0xDF`. The engine moves a break before one of those back by a character or more, which the word wrap then moves to a space anyway.
- The save slots hold their text in these codes. When a rebuilt patch assigns them differently, older saves show wrong letters in their preview until they are saved again.
- The images, the manual and the opening's cards draw Unicode from the bundled fonts in `crates/images/fonts`. Those are cut down to Western European letters.

### The shadow quad

Each glyph's shadow must land where the engine draws it, which is not 1:1 with the fill. The engine draws the shadow cell stretched over a 36×36 quad, centred on the 32×32 fill cell. Shadow texel `u` lands at `u * 9/8 - 2` pixels from the fill cell, sampled bilinearly. A probe font with marked texels measured this. A shadow drawn 1:1 with its fill therefore lands `(u - 16) / 8` pixels off. Left-aligned glyphs' shadows shift left, and wide glyphs' shadows smear.

The rasteriser draws the shadow in the quad's texels instead. It scales the outline by 8/9, places it at `(offset + 2 - cell position) * 8/9` and blurs it with sigma * 8/9. `SHADOW_BLEED` and `SHADOW_STRETCH` hold the two numbers. A test in `crates/builder/src/fonts.rs` checks every Latin glyph's shadow on screen against its intended place.

## The movies

Both movies show Japanese on screen, so the patch rebuilds them.

### The opening

The Vita's `op00.mp4` and Steam's `mov/op00_kfx.wmv` come from one HD master with the same edit and mix. The Steam file adds karaoke lyrics in English. The patch rebuilds the Vita movie from Steam's picture and keeps the Vita's audio.

- On a constant-rate timeline (`fps=30000/1001` before `trim`), Steam frame n is Vita frame n. The Vita has 4,566 frames, and Steam's extra frames are black. FFmpeg's rawvideo path and its `fps` filter disagree by one frame on the WMV's 43 ms start, and only the `fps` timeline matches.
- The Vita frame is the 1280×720 master scaled by 0.76 and centre-cropped. Cropping Steam to 1264×716 at (8, 2), then scaling to 960×544, reproduces it. The lyrics keep a margin inside that crop.
- Both are BT.709 limited range, so no colour conversion happens.
- Steam's WMA sits 1.7 ms from the Vita's AAC, with no drift and the same gain. The Vita track is copied packet for packet.
- The game plays movies through `SceAvPlayer`, so the encode keeps the original's x264 shape: High@3.1, 3 references, 3 B-frames, keyint 200, VBV 15,000 kbit/s. Only the average bitrate rises, from 4,000 to 6,000 kbit/s. `crates/patcher/src/assets.rs` holds the recipe.

`crates/native` runs one x264 thread per encode. x264's rate control across frame threads depends on timing, and one thread keeps every build byte-identical.

### The opening name cards

Eight cards show a character's name in black kanji over a white band at the top of the frame. `crates/opening/src/cards.rs` records where and when each shows. The patch replaces the kanji with the `opening_cards` names of `translation.json`, or else Steam's English, and keeps the large romanised lettering behind them.

The patch rebuilds the band instead of painting over it. Within one row of a band, each frame is the sum of a few layers' row images. Each layer moves at its own steady speed and fades by its own strength per frame. The layers are the panning shot, the sliding lettering, and sometimes a second shot or white. The kanji hold still, so what they cover in one frame shows in others. A least-squares fit over the uncovered pixels recovers each layer (`crates/opening/src/solve.rs`).

- The kanji mask is every pixel that stays darker than 205 over the hold, grown 3 px, or 9 px while the kanji blur in.
- While a card leaves, the next shot is unknown. So the kanji's darkening is taken back at its measured strength per pixel.
- The English is Crimson Pro, black, with the kanji's shadow. Each letter fades and sharpens with the kanji at its place, so the stagger and the exits follow the movie.

The repo holds only frame numbers, speeds and columns. The patcher measures everything else from the player's movie.

The theme song credit stays bilingual. The fit can't recover one of its shots, which shows only behind near-opaque lettering and pans too little to uncover.

### The ending

The Vita's `ed00.mp4` is Steam's second staff roll (Seen 9999 entry 1) rendered for 16:9, without lyrics. Only Vita `seen6803` plays it. Vita time 0 is Steam's roll start, and every CG change lands on Steam's millisecond schedule. The music is the same track and length.

Patching the Vita video would mean removing burned-in Japanese from 75 s of crossfading CGs, which amounts to re-rendering them. So `crates/ending/src/movie.rs` recomposes all 8,452 frames from Steam's CGs. Each CG takes the Vita's own framing, a static scale and crop fitted per CG. The layers, bottom to top, are CG, title card, roll, border and lyrics. Compositing is integer fixed-point, so frames are identical on every machine. The Vita's AAC track is copied.

The rebuild keeps the original movie's measured roll: three sheets stacked at 1:1, moving 349 px every 150 frames. The original has a capture glitch at 231.2 s, where its roll jumps back 59 px. The rebuild scrolls straight through it.

### Ending lyrics

Steam's lyric overlays are 1280×960, with the romaji and Japanese block in rows 25 to 104 and the English in rows 905 to 954. A 16:9 crop cuts both. So each overlay is scaled by 0.75, with its upper half moved up 8 px and its lower half up 182 px. That puts the lines on the border's white bands, inside the frame (`OVERLAY_SCALE`, `TOP_SHIFT`, `BOTTOM_SHIFT`).

### Staff rolls

The staff rolls are images of Japanese credits, so the patch redraws them in English. The three in-engine rolls (event tasks 19 to 21) and the movie use sheets in `imgcg`. A roll is three 800-px-wide textures of 2048, 2048 and 1024 rows. The eboot scrolls the stack over a fixed distance and fades it at a fixed time. The Japanese roll's last line reaches mid-screen as the fade starts, so the English must end no lower. The patcher reads that bound from the player's own tail sheets.

`crates/ending/src/credits.txt` lists the rolls with everyone's names. Its headings, roles and characters are IDs in the `credits` section of `translation.json`.

The English adds Steam's localisation staff, so `crates/ending/src/roll.rs` shrinks the line pitch until every roll fits. The three in-engine rolls share an identical first sheet, and which sheet belongs to which roll is unknown. So all three break to their second sheet at the same entry.

## Testing in Vita3K

Vita3K runs the patched game on a PC, so most checks need no Vita.

- Vita3K has no rePatch and no `app0:` overlay. Copy the output over a copy of the installed `ux0/app/PCSG00415`, with hard links for the untouched files. An empty `imgsys.tbl` laid over the game keeps the screen black, which proves the overlaid file is read.
- The title screen plays `op00.mp4` after about a minute idle, through the same `Event_PmfMovie` path. Laying `ed00.mp4` over `op00.mp4` tests the ending without playing to it. Vita3K decodes with FFmpeg, so a clean run proves the stream parses, not that hardware keeps up.
- `sceClibPrintf` reaches Vita3K's log. The payload logs every message-window layout over 3 lines there.
- The game polls input once per frame, so send keys to the window with a short hold. A mouse press is a front touch at the same coordinates. The IME takes the PC keyboard directly.
- Voice checks need the default names, since other names turn voices off. SDL's disk audio driver captures the output for timing.
