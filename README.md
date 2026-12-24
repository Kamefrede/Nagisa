# Nagisa

An English patch for the Japanese PS Vita release of CLANNAD (`PCSG00415`).

Nagisa is a patcher that runs on your PC. It reads your copy of the Vita game and your Steam copy of CLANNAD, and builds an English rePatch folder for the Vita. The story text is the Steam release's English translation, unchanged. The menus, images, manual and both movies are English too.

The repo holds no game data and none of the Steam release's text or art. You bring both games.

Nagisa isn't affiliated with Key, Prototype, Sekai Project or FineThenIWill. Report bugs in this patch here, not to them.

## What you need

On the Vita:

- A hacked Vita. When yours isn't hacked yet, follow [vita.hacks.guide](https://vita.hacks.guide).
- CLANNAD `PCSG00415` version 01.00, installed in `ux0:app`. When an update sits in `ux0:patch/PCSG00415`, delete that folder.
- The [rePatch reDux0](https://github.com/dots-tb/rePatch-reDux0) and [NoNpDrm](https://github.com/TheOfficialFloW/NoNpDrm) plugins, and [VitaShell](https://github.com/TheOfficialFloW/VitaShell).
- About 1.5 GB free on the memory card.

When you bought the game, start it once with NoNpDrm installed, then close it. NoNpDrm then writes the licence the patcher needs to decrypt the game. A game installed from a NoNpDrm dump carries that licence already.

Game cards are untested. A game card plays from `gro0:app`, which none of the steps below cover.

On your PC:

- CLANNAD from Steam. To find its folder, right-click CLANNAD in Steam, then pick Manage, then Browse local files.
- About 3 GB free on your system drive for work files. The patcher deletes them when it's done.
- A USB cable for the Vita. Without one, you need about 4.5 GB more for a copy of the game and the output.

## Getting the patcher

1. Download the zip for your system from the [Releases page](https://github.com/Kamefrede/Nagisa/releases).
2. Unpack it. There is nothing to install.
3. Keep the files of the `Nagisa` folder together. The patcher takes its texts from the `translation` folder next to it.

The executable is `nagisa.exe` on Windows and `nagisa` on Linux. When Linux doesn't start it, your unpacker dropped its permission: run `chmod +x nagisa`.

## Patching over USB

VitaShell's USB mode shows the Vita's memory card on your PC as a drive, so nothing needs copying.

1. Connect the Vita to your PC with a USB cable.
2. Open VitaShell and press SELECT. The memory card shows up on your PC.
3. Double-click the patcher. It finds the game on the memory card, then asks for your Steam CLANNAD folder.
4. When it asks whether to write the patch to the memory card, pick Yes. It writes `ux0:rePatch/PCSG00415` and nothing else.
5. Wait about 5 to 10 minutes. Then close VitaShell's USB connection and start a new game.

## Patching a copy

1. With VitaShell, copy `ux0:app/PCSG00415` to your PC as it is, for example over FTP. Don't use "Open decrypted".
2. When you bought the game, also copy `ux0:nonpdrm/license/app/PCSG00415/6488b73b912a753a492e2714e9b38bc7.rif`.
3. Run the patcher. Either pick the folders when it asks, or drag the game folder, the Steam folder and the `.rif` onto it.
4. Pick an output folder outside the game folder.
5. Install the output on the Vita as [Installing a copied patch](#installing-a-copied-patch) describes.

To skip the dialogs, run the patcher from a terminal with `--vita`, `--steam` and `--out`. `--help` lists every flag. On Linux, the dialogs need a graphical desktop and `zenity`.

The patcher checks every file it reads against a checksum, and names the file that doesn't match. When a Steam file fails, verify the game's files in Steam and run the patcher again.

## Installing a copied patch

The output folder holds `rePatch/PCSG00415`, a `README.txt` with these steps and `THIRD_PARTY_LICENSES.txt`.

1. When `ux0:rePatch/PCSG00415` exists on the Vita, delete it. Files left from an earlier patch would mix with the new one.
2. Copy the `rePatch` folder to the root of `ux0:`. When a `rePatch` folder is already there, merge the two.
3. Check that `eboot.bin` sits in `ux0:rePatch/PCSG00415/`.
4. Start the game and begin a new game.

To uninstall, delete `ux0:rePatch/PCSG00415/`. Saves from the Japanese game or from FineThenIWill's patch aren't supported.

## What the patch changes

- Every story message uses the Steam English, matched to the Vita script by voice. Speaker names, save labels, save dates and the engine's prompts are English too.
- A few messages exist only on the Vita. Claude, an AI model, wrote their English in the Steam translation's style. They sit in the `lines` section of [`translation.json`](translation/translation.json) for review.
- Images with text use the Steam English art, scaled to the Vita. Images Steam lacks, and all 26 manual pages, are redrawn with English text. That text sits in the `images` and `manual` sections of the same file.
- The opening is the Steam karaoke version, with English lyrics and name cards. The ending movie is rebuilt from the Steam art, with English credits. The in-game staff rolls are English.
- The text uses a new font, Literata, in all four font slots of the config.

The English also needed new game code:

- Lines wrap between words. A message too long for one text box splits into two, and the voice carries on into the second.
- Name entry takes an English name of up to 16 letters and digits.
- A long choice wraps inside a taller button.
- Glossary terms show in red. Press D-pad right, or touch a red term, to open the Dangopedia glossary page. Reading a term unlocks its entry. The config can give D-pad right back to the text.

[FineThenIWill's v1.0 patch](https://gbatemp.net/threads/release-clannad-ps-vita-english-version.615639/) was the first English patch for this release, and this patch learned a lot from it. A player sees these differences:

- You can play under your own name.
- Names that change as the story goes work as on Steam.
- The text uses Literata, a book typeface, with a lighter shadow drawn for it.
- Glossary terms show in red and open Steam's Dangopedia page, and a notice shows when an entry unlocks.
- The ending credits, the in-game staff rolls, the whole config and all 26 manual pages are English.

## Other languages

The patcher can build the patch in another language, from the `translation` folder next to it.

To use a translation:

1. Delete the contents of the `translation` folder.
2. Put the translation's files there.
3. Run the patcher as usual. It prints the language that it builds.

You still need your unmodified Steam copy, whatever the language.

To make a translation, follow [the translators' guide](docs/translating.md). The download holds it as `TRANSLATING.md`. A translation can replace the menus, images, manual, credits, names and story, and take the story from a fan translation of the Steam release. The patcher checks all of it before it builds, and lists every text that doesn't fit.

## Known limitations

- Trophies stay Japanese.
- Skip to next choice (R2) froze once in four tries in the Vita3K emulator. When it freezes for you, please report it.
- After the system menu or the config closes, the red terms on screen may show white until the next message.

## Building from source

The repo pins its toolchain in `rust-toolchain.toml`, and rustup picks it up. You also need a C compiler and libclang (`libclang-dev` on Debian and Ubuntu).

1. Build the static FFmpeg and x264 as [`crates/native/README.md`](crates/native/README.md) describes. It also covers the Windows cross build.
2. Run `cargo build --release`. The patcher lands at `target/release/nagisa`. Without a `translation` folder next to it, it builds the English patch.
3. To pack the zip that players download, run `release/package.sh target/release/nagisa nagisa.zip`.

The C code the patch adds to the game lives in [`payload/`](payload). Its build, `payload/payload.bin`, is committed, so you need VitaSDK only to change it. [`payload/Makefile`](payload/Makefile) explains the rebuild. [`docs/technical.md`](docs/technical.md) explains how the patch works.

`cargo test` runs the quick suite. The golden and flow tests skip unless these variables point at your own game data:

| Variable | Contents |
|---|---|
| `CLANNADVITA_VITA_APP` | `ux0:app/PCSG00415` copied as it is, still encrypted, with a NoNpDrm `work.bin` |
| `CLANNADVITA_VITA_DIR` | `PCSG00415` with PFS removed, by VitaShell's "Open decrypted" or psvpfstools |
| `CLANNADVITA_STEAM_DIR` | The Steam `CLANNAD` folder |
| `CLANNADVITA_LICENSE` | The NoNpDrm licence, a `.rif` or `work.bin` |
| `CLANNADVITA_SCRIPTS_DIR` | The 234 `.psb` scripts unpacked from the `imgscr` archive |

With `VITASDK` set, the tests also rebuild `payload.bin` and fail when the committed one is stale. `CLANNADVITA_PATCHER_OUT`, `CLANNADVITA_EBOOT_OUT`, `CLANNADVITA_TEXT_OUT`, `CLANNADVITA_REVIEW_DIR` and `CLANNADVITA_ALIGN_DUMP` make some tests write their results to the named folder for review. A full run takes several minutes, mostly for the movies.

## Cutting a release

The Release workflow builds and publishes a release. Only a maintainer can start it.

1. Set `version` in `[workspace.package]` of `Cargo.toml`, such as `1.0.0`.
2. Run `cargo check` to update `Cargo.lock`, then commit and push both files.
3. Start the workflow with `gh workflow run release.yml --ref main -f version=1.0.0`, or from Actions on GitHub.

The workflow runs the lints and tests, builds both patchers, smoke-tests them from their unpacked zips, then tags the commit `v<version>` and publishes the release. When a step before the tag fails, fix the cause and run it again. When the release step fails, delete the new tag first. The first run builds FFmpeg twice and takes about 30 minutes. Later runs reuse that build from the cache.

## Credits

- Key made CLANNAD, and Prototype made the Vita release.
- Sekai Project made the English translation this patch uses.
- [FineThenIWill](https://gbatemp.net/threads/release-clannad-ps-vita-english-version.615639/) made the first English Vita patch, which showed what the game's files needed.
- [dots-tb](https://github.com/dots-tb) made rePatch. [TheFloW](https://github.com/TheOfficialFloW) made NoNpDrm and VitaShell.
- The [VitaSDK](https://github.com/vitasdk) team built the payload's toolchain.

The patcher's code draws on these projects:

- The PFS decryption follows [psvpfstools](https://github.com/motoharu-gosuto/psvpfstools) by motoharu-gosuto, and its description in [vitaslop](https://github.com/cretz/vitaslop) by cretz. No code is copied from either.
- The game-code decryption is ported from [Vita3K](https://vita3k.org). The engine research ran in its emulator.
- The signing is ported from `vita-make-fself` in [vita-toolchain](https://github.com/vitasdk/vita-toolchain).
- [FFmpeg](https://ffmpeg.org) and [x264](https://www.videolan.org/developers/x264.html) encode the movies.
- [Literata](https://github.com/googlefonts/literata), M PLUS 1p, [Crimson Pro](https://github.com/Fonthausen/CrimsonPro) and [Caveat](https://github.com/googlefonts/caveat) set the English text.

The staff roll credits the Vita port's staff too. Claude romanized their names and translated their roles from the Japanese. [`credits.txt`](crates/ending/src/credits.txt) marks those lines, and the roles sit in the `credits` section of [`translation.json`](translation/translation.json).

## Licence

Nagisa is GPL-3.0-or-later. See [`LICENSE`](LICENSE).

The patcher bundles third-party code under its own licences:

- FFmpeg, built as GPL-3.0-or-later, and x264, GPL-2.0-or-later. Each release attaches their source.
- The Vita3K decryption code, GPL-2.0-or-later, and the vita-toolchain signing code, MIT.
- The four fonts, under the SIL Open Font License 1.1.
- The Rust libraries, each under its own licence.

`nagisa --licenses` prints every notice.
