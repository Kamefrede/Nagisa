Nagisa: an English patch for the Japanese PS Vita release of CLANNAD (PCSG00415)

Nagisa is a patcher that runs on your PC. It reads your copy of the Vita game and your Steam
copy of CLANNAD, and builds an English rePatch folder for the Vita. This folder holds no game
data. You bring both games.

Keep the files of this folder together. The patcher takes its texts from the translation folder
next to it.


WHAT YOU NEED

On the Vita:
- A hacked Vita. When yours isn't hacked yet, follow https://vita.hacks.guide.
- CLANNAD PCSG00415 version 01.00, installed in ux0:app. When an update sits in
  ux0:patch/PCSG00415, delete that folder.
- The rePatch reDux0 and NoNpDrm plugins, and VitaShell.
- About 1.5 GB free on the memory card.

When you bought the game, start it once with NoNpDrm installed, then close it.

On your PC:
- CLANNAD from Steam. To find its folder, right-click CLANNAD in Steam, then pick Manage, then
  Browse local files.
- About 3 GB free on your system drive for work files.
- A USB cable for the Vita.


PATCHING OVER USB

1. Connect the Vita to your PC with a USB cable.
2. Open VitaShell and press SELECT. The memory card shows up on your PC.
3. Double-click the patcher: nagisa.exe on Windows, nagisa on Linux. It finds the game on the
   memory card, then asks for your Steam CLANNAD folder.
4. When it asks whether to write the patch to the memory card, pick Yes. It writes
   ux0:rePatch/PCSG00415 and nothing else.
5. Wait about 5 to 10 minutes. Then close VitaShell's USB connection and start a new game.

To uninstall, delete ux0:rePatch/PCSG00415/. Saves from the Japanese game aren't supported.

The README on the web also covers patching without a cable:
https://github.com/Kamefrede/Nagisa#readme


OTHER LANGUAGES

To use a translation, delete the contents of the translation folder and put the translation's
files there. Then run the patcher.

To make one, read TRANSLATING.md.


Report bugs at https://github.com/Kamefrede/Nagisa/issues. Nagisa is free software under the
GNU GPL, version 3 or later. "nagisa --licenses" prints the notices of the code it contains.
