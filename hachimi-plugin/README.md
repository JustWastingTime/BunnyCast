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

- The race file that's loaded, and the race clock
- **Show overlay in game**, **Standings**, **Tracker**, **Right side**, **Gaps** (the gap to the runner ahead: metres while racing, seconds at the finish), **Highlights** (a "!" on the tracker over a runner who is about to gain 2+ places in the next 4 seconds; the race file knows what comes next)
- **Size**, standings **Height** (Up/Down; 50% is centred above the tracker) and **Opacity**
- **Hide/show game UI**: presses Hachimi's own hide-UI key for you. It only works
  when Hachimi's **Hide ingame UI hotkey** setting is on; the menu says so when it's off.
  Hachimi's own **Danger Zone > Toggle game UI** button does the same thing.
- **Teams...**: every player from your races is saved automatically. Add your
  tournament's teams, rename them, and pick a team for each player from a dropdown.
  Teams take colours in list order: blue, red, yellow, green, purple, orange, teal, pink.
  A team player shows on the standings as `Player [Team 3]` with a stripe in the team
  colour, and wears a ring of that colour on the tracker (in game and in OBS).
  Players in the current race are listed first, marked `*`. **Reset (tournament over)**
  clears all players and teams (click it twice within 5 seconds).
- Whether the BunnyCast app (for OBS) is connected

Settings are saved in `hachimi/bunnycast.json`. You can also set:

- `teams` and `labels` (player → team), e.g. `"teams": ["Team 1"]`, `"labels": { "Bakushin": "Team 1" }` (easier from the menu)
- `accent`: a colour like `"#ff6fae"`
- `raceFolder`: a different race files folder

If the menu says **"This race has no new race file"**, the newest file is older
than this race. This can happen when horseACT doesn't save that race type, for
example career races if you turned those off.

## What it does NOT do

- **No hooks.** It never uses Hachimi's interceptor and patches no game code.
- It doesn't write game memory or call any game methods. It reads a few fields
  (`RaceManager` → `_horseManager` → `_reader` → `_curTime`) on the game's main
  thread through Hachimi's plugin API.
- It sends nothing to the game's servers. The only network use is
  `127.0.0.1:5310`, to the BunnyCast app when it's running.

It still runs inside the game like any Hachimi plugin. It adds no hooks, but it
is not zero contact with the game.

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
