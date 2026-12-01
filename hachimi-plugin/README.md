# BunnyCast for Hachimi-Edge

Draws the BunnyCast overlay (standings and race tracker) **inside the game
window**, in step with the game's own race clock. It works on its own: it reads
the race files horseACT saves, so you don't need to run `BunnyCast.bat` to see it.

`BunnyCast.bat` (the BunnyCast app) is now only for the **OBS browser source**.
If it's running, the plugin also keeps the OBS overlay in step with the game.

## Install

1. Copy `bunnycast.dll` into the `hachimi` folder in your game folder
   (next to `config.json`).
2. Add it to `load_libraries` in `hachimi/config.json`, next to your other plugins:
   ```json
   "load_libraries": ["horseACT.dll", "hachimi\\honse_tracker.dll", "hachimi\\bunnycast.dll"]
   ```
3. Optional, for **Hide/show game UI**: in Hachimi's settings turn on
   **Hide in-game UI hotkey** (the default key is Insert).
4. Restart the game.

## How it works

- **Race data:** horseACT writes a race file in the lobby, before each race, into
  `Saved races` (it finds the folder from horseACT's own settings). The plugin
  loads the newest one.
- **Timing:** while a race is on screen the plugin reads the race's current time
  20 times a second. This is the same value Hachimi's own race playback slider
  uses. The overlay is drawn at exactly that time every frame, so pauses, skipped
  cut-ins and fast-forwarding all stay in step.
- **Drawing:** Hachimi calls each plugin once per frame (its "present callback"),
  just before the frame is shown. The plugin draws there, then puts the graphics
  state back as it was. OBS **Game Capture** records the in-game overlay too.

## The Hachimi menu

- The race file that's loaded, and the race clock (if it says "waiting for the
  game to start" in a race, press **Start race clock now**)
- **Show overlay in game**
- **Show:** Standings, Tracker, Gaps (to the runner ahead: metres while racing,
  seconds at the finish), Running style (an icon: four arrows, the lit one shows End / Late / Pace / Front),
  Highlights, Players first (player name as the main line, uma under it)
- **Layout:** Right side, Size, standings Height, Opacity
- **Teams:** opens the team manager. Every player from your races is saved
  automatically. Add your tournament's teams (colours in list order: blue, red,
  yellow, green, purple, orange, teal, pink) and pick a team per player. Team
  players show a coloured stripe and team tag on the standings, and a ring in
  the team colour on the tracker. **Reset (tournament over)** clears everything
  (click twice).
- **Game UI:** **Hide game UI during races** hides the game's UI when the gates
  open and shows it again once everyone has finished (for the win/lose scene).
  **Hide/show now** toggles it by hand. Both press Hachimi's own hide-UI key, so
  Hachimi's **Hide ingame UI hotkey** setting must be on. After each ult
  cut-in, BunnyCast quickly shows and re-hides the UI (a split-second flicker),
  because a cut-in with the UI hidden leaves the skill popups small and centred.
- **Skip ult animations** (off by default): stops ult cut-ins from playing, so
  the race just carries on with the skill banner. **This is the only option that
  hooks the game.** It hooks `RaceSkillCutInReserveCreator.AddCutInInfo` (the
  same idea honse-tracker uses; our own code) and changes what the game does, so
  use it at your own risk. Nothing is hooked until you turn it on. Turning it off
  lets every ult play again; the hook itself stays until the game closes. If
  another mod already skips cut-ins, leave this off.

**Highlights:** the race file already knows what happens next. A white "!" pops
up over a runner who will gain 3+ places in the next 6 seconds, or 2+ places
into the top 3. It stays until they get there. At most 2 at a time, and not in
the first 5 seconds.

Settings are saved in `hachimi/bunnycast.json`. You can also set:

- `teams` and `labels` (player → team), e.g. `"teams": ["Team 1"]`, `"labels": { "Bakushin": "Team 1" }` (easier from the menu)
- `accent`: a colour like `"#ff6fae"`
- `raceFolder`: a different race files folder

If the menu says **"This race has no new race file"**, the newest file is older
than this race. This can happen when horseACT doesn't save that race type, for
example career races if you turned those off.

## What it does NOT do

- **No hooks** with default settings. It only uses Hachimi's interceptor if you
  turn on **Skip ult animations** (see above).
- It doesn't write game memory. It reads a few fields (`RaceManager` →
  `_horseManager` → `_reader` → `_curTime`) and calls one read-only getter
  (`RaceManagerReplayBase.IsPlayingCutIn`, the same one Hachimi uses for its race
  slider) on the game's main thread through Hachimi's plugin API.
- It sends nothing to the game's servers. The only network use is
  `127.0.0.1:5310`, to the BunnyCast app when it's running.

It still runs inside the game like any Hachimi plugin. With default settings it
adds no hooks, but it is not zero contact with the game.

## Build from source

```
# on Linux/macOS (cross-compile; needs MinGW-w64)
rustup target add x86_64-pc-windows-gnu
cargo build --release                         # -> target/x86_64-pc-windows-gnu/release/bunnycast.dll

# on Windows
cargo build --release --target x86_64-pc-windows-msvc   # -> target/x86_64-pc-windows-msvc/release/bunnycast.dll
```

Testing without the game:

- `examples/fake_host.rs` pretends to be Hachimi with a running race (gates
  open, a skipped cut-in, a pause). It checks the clock, the menu, file loading
  and the OBS sync.
- `examples/preview.rs` draws the in-game overlay to an image on the CPU from a
  race file at a chosen time.
