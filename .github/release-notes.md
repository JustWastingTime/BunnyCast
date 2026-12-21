**New in v1.2.1:** fixes the game UI getting flipped (hidden before the race with no Skip button, shown with ghosted copies during it, blank between Champions Meet races). BunnyCast now presses Hachimi's hide-UI key only when the gates open and at the finish, with no extra show/hide around ults. Skill popups after an ult may now sit smaller while the UI is hidden.

**v1.2.0:** themes. Pick one of six built-in looks (Midnight, the original, plus Daylight, Neon, Carbon, Sakura and Broadcast) under **Theme** in BunnyCast's menu, or open the **Theme editor** to change every colour (team colours included), opacity and corners, and save your own. While the editor is open outside a race, a preview race plays on screen.

**v1.1.0:** your own logo above the standings. Save a PNG as `bunnycast_logo.png` in the `hachimi` folder, then use **Show → Logo** and **Layout → Logo size**.

**Download `bunnycast.dll` below.**

1. Copy `bunnycast.dll` into the game folder (next to the game's `.exe`).
2. Open `hachimi\config.json` and add it to `windows.load_libraries`, e.g. `"load_libraries": ["bunnycast.dll"]` (keep your other plugins in the list).
3. Optional: turn on **Hide in-game UI hotkey** in Hachimi's settings so BunnyCast can hide the game UI during races.
4. Start the game. BunnyCast is in Hachimi's menu.

Needs Hachimi-Edge and the horseACT plugin (BunnyCast reads its race files). See the [README](https://github.com/JustWastingTime/BunnyCast#readme) for everything else.

With default settings BunnyCast adds no hooks. The optional **Skip ult animations** setting is off by default and is the only part that hooks the game.
