**New in v1.2.1:** hide single parts of the race UI. **Game UI → Hide during races** has Commentary, Race progress (top bar), Umas on the left and Buttons (Skip etc.). They're hidden from the gates opening until the finish; the pre-race cutscene and its Skip button are left alone. This replaces **Hide game UI during races** and its use of Hachimi's hide-UI key, which could leave the UI flipped (hidden before the race, shown during it).

**v1.2.0:** themes. Pick one of six built-in looks (Midnight, the original, plus Daylight, Neon, Carbon, Sakura and Broadcast) under **Theme** in BunnyCast's menu, or open the **Theme editor** to change every colour (team colours included), opacity and corners, and save your own. While the editor is open outside a race, a preview race plays on screen.

**v1.1.0:** your own logo above the standings. Save a PNG as `bunnycast_logo.png` in the `hachimi` folder, then use **Show → Logo** and **Layout → Logo size**.

**Download `bunnycast.dll` below.**

1. Copy `bunnycast.dll` into the game folder (next to the game's `.exe`).
2. Open `hachimi\config.json` and add it to `windows.load_libraries`, e.g. `"load_libraries": ["bunnycast.dll"]` (keep your other plugins in the list).
3. Start the game. BunnyCast is in Hachimi's menu.

Needs Hachimi-Edge and the horseACT plugin (BunnyCast reads its race files). See the [README](https://github.com/JustWastingTime/BunnyCast#readme) for everything else.

With default settings BunnyCast adds no hooks. The optional **Skip ult animations** setting is off by default and is the only part that hooks the game.
