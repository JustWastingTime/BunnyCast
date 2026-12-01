**Download `bunnycast.dll` below.**

1. Copy `bunnycast.dll` into the game folder (next to the game's `.exe`).
2. Open `hachimi\config.json` and add it to `windows.load_libraries`, e.g. `"load_libraries": ["bunnycast.dll"]` (keep your other plugins in the list).
3. Optional: turn on **Hide in-game UI hotkey** in Hachimi's settings so BunnyCast can hide the game UI during races.
4. Start the game. BunnyCast is in Hachimi's menu.

Needs Hachimi-Edge and the horseACT plugin (BunnyCast reads its race files). See the [README](https://github.com/JustWastingTime/BunnyOverlay#readme) for everything else.

With default settings BunnyCast adds no hooks. The optional **Skip ult animations** setting is off by default and is the only part that hooks the game.
