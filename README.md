# BunnyCast

A clean race overlay for Umamusume: Pretty Derby streams. It shows live
**standings** and a **race tracker**, in two ways:

- **In the game window**, with the Hachimi-Edge plugin (`hachimi-plugin/`). It
  stays in step with the game's own race clock, and OBS Game Capture records it.
- **As an OBS browser source**, with the BunnyCast app (this folder, Node.js).

Both read the race files that the horseACT plugin saves before each
race, so positions, lanes and the final order are exact.

Features:

- Standings with a team tag and team colour per player (`Player [Team 3]`), and optional gaps to the runner ahead
- A team manager in the Hachimi menu: every player you race is saved, you
  define the tournament's teams and pick a team per player. Reset it when the
  tournament is over.
- Hidden on the lineup screen, fades in when the gates open
- ▲/▼ position changes appear for a moment when someone moves
- Race tracker that starts at the left edge, follows the pack and stops at the goal

## Safe by design

- The BunnyCast app **never touches the game**. It runs a small web server on
  your own PC (`127.0.0.1:5310`) and only reads race files.
- The Hachimi plugin runs inside the game like any Hachimi plugin. With default
  settings it **adds no hooks of its own**, writes no game memory and sends
  nothing to the game's servers. It reads the race clock (and whether an ult
  cut-in is playing) through Hachimi's plugin API.
- The one exception is the optional **Skip ult animations** setting, off by
  default, which hooks the game's cut-in queue. It's marked with a warning in
  the menu. Details are in [`hachimi-plugin/README.md`](hachimi-plugin/README.md).

## In-game overlay (Hachimi-Edge)

1. Download `bunnycast.dll` from the [Releases](../../releases) page.
2. Copy it into the `hachimi` folder in your game folder (next to `config.json`).
3. Add it to `load_libraries` in `hachimi/config.json`:
   ```json
   "load_libraries": ["horseACT.dll", "hachimi\\bunnycast.dll"]
   ```
4. Restart the game. BunnyCast's controls are in the Hachimi menu.

## OBS overlay (BunnyCast app)

1. Install [Node.js](https://nodejs.org) (LTS).
2. Double-click `BunnyCast.bat`. The control room opens in your browser.
3. In OBS add a **Browser Source**: `http://127.0.0.1:5310/broadcast`, 1920 × 1080.

It watches `Documents\Saved races` (and its subfolders) for new race files.
If the Hachimi plugin is installed, it keeps the OBS overlay in step with the
game. Without it, press **Gates open!** in the control room when the race starts
(or use `tools/BunnyCast-hotkeys.ahk` with AutoHotkey v2: F9 gates open,
F10/F11 nudge).

From a terminal: `npm start`. Tests: `npm test`.

## Building the plugin

See [`hachimi-plugin/README.md`](hachimi-plugin/README.md#build-from-source).
The GitHub Actions workflow builds `bunnycast.dll` on every push.

## Project layout

```
server.js, src/        BunnyCast app (race engine, race file parser, settings)
public/                OBS overlay and control room pages
test/                  Node tests (npm test)
hachimi-plugin/        Hachimi-Edge plugin (Rust): menu, team manager, in-game overlay
tools/                 Optional AutoHotkey hotkeys
```

## License

MIT
