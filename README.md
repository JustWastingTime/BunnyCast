# BunnyCast

A race overlay for Umamusume, drawn **inside the game window** by a
[Hachimi-Edge](https://github.com/kairusds/Hachimi-Edge) plugin: live standings
and a race tracker, in step with the game's own race clock. Made for streaming
room matches and tournaments.

- Standings with gaps, running style icons, team colours and ▲/▼ position changes
- A race tracker that starts at the left edge, follows the pack and stops at the goal
- Hides the game's UI during the race and brings it back for the win/lose scene
- Everything set from Hachimi's own menu

## Install

You need Hachimi-Edge, and the horseACT plugin saving race files
(BunnyCast reads the race from them).

1. Download `bunnycast.dll` from the [latest release](../../releases/latest).
2. Copy it into the game folder (next to the game's `.exe`).
3. Open `hachimi\config.json` in the game folder and add the DLL to `windows.load_libraries`:
   ```json
   "load_libraries": ["bunnycast.dll"]
   ```
   If you already have other plugins there, add it to the list, e.g.
   `["horseACT.dll", "hachimi_longshot.dll", "bunnycast.dll"]`.
4. Optional, for hiding the game UI: in Hachimi's settings turn on
   **Hide in-game UI hotkey** (the default key is Insert).
5. Start the game. BunnyCast appears in Hachimi's menu.

Updating: replace `bunnycast.dll` with the new one while the game is closed.
Settings are kept in `hachimi\bunnycast.json`.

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
  state back as it was.
  OBS **Game Capture** picks the overlay up like any other part of the game.

## The Hachimi menu

- The race file that's loaded, and the race clock (if it says "waiting for the
  game to start" in a race, press **Start race clock now**)
- **Show overlay in game**
- **Show:** Standings, Tracker, Gaps (to the runner ahead: metres while racing,
  seconds at the finish), Running style (an icon: four arrows, the lit one shows End / Late / Pace / Front),
  Highlights, Players first (player name as the main line, uma under it), Logo
- **Layout:** Right side, Size, standings Height, and (with Logo on)
  Logo size and **Reload logo**
- **Theme:** pick a theme (Midnight, the original dark glass look, is the
  default; also Daylight, Neon, Carbon, Sakura and Broadcast, plus any you
  saved), set the panel Opacity, or open the **Theme editor**. The editor
  changes every colour (panel, border, text, second line, dim text, accent,
  gain/loss arrows and the eight team colours) as hex codes (`#rrggbb`, or
  `#rrggbbaa` for see-through), plus Opacity and Corners. **Save** keeps your
  colours as your own theme; **Undo changes** goes back to the theme as you
  picked it. While the editor is open outside a race, a made-up race plays on
  screen so you can see the theme (turn off **Preview on screen** to hide it).
  Themes are stored in `bunnycast.json` (`theme` and `savedThemes`).
- **Teams:** opens the team manager. Every player from your races is saved
  automatically. Add your tournament's teams (colours come from the theme, in list order; by default blue, red,
  yellow, green, purple, orange, teal, pink) and pick a team per player. Team
  players show a coloured stripe and team tag on the standings, and a ring in
  the team colour on the tracker. **Reset (tournament over)** clears everything
  (click twice).
- **Game UI:** **Hide game UI during races** hides the game's UI when the gates
  open and shows it again once everyone has finished (for the win/lose scene).
  **Hide/show now** toggles it by hand. Both press Hachimi's own hide-UI key, so
  Hachimi's **Hide ingame UI hotkey** setting must be on. BunnyCast presses it
  only twice per race (gates open, finish). Hachimi's key hides whatever UI is
  on at that moment, so extra presses during ults or screen changes could leave
  it flipped (hidden before the race, shown during it). If that ever happens,
  press the key once outside a race, or restart the game.
- **Hide parts of the race UI** (in Game UI): after your first race this lists
  the pieces of the game's race screen (commentary, the runner icons, ...). Tick
  one and BunnyCast switches just that piece off in every race, so the rest,
  such as Skip, stays usable. Use this instead of **Hide game UI during races**.
  The list also goes to Hachimi's log ("race UI pieces").
- **Skip ult animations** (off by default): stops ult cut-ins from playing, so
  the race just carries on with the skill banner. **This is the only option that
  hooks the game.** It hooks `RaceSkillCutInReserveCreator.AddCutInInfo` (the
  same idea honse-tracker uses; our own code) and changes what the game does, so
  use it at your own risk. Nothing is hooked until you turn it on. Turning it off
  lets every ult play again; the hook itself stays until the game closes. If
  another mod already skips cut-ins, leave this off.

**Logo:** put your own PNG in the `hachimi` folder as `bunnycast_logo.png` and
it shows centred above the standings, no wider than the box (transparency is
kept). Logo size sets its height (30-300px at 1080p, default 80). A changed file
is picked up within a couple of seconds, or press **Reload logo**. Big images
are scaled down to 1024px on load.

**Highlights:** the race file already knows what happens next. A white "!" pops
up over a runner who will gain 3+ places in the next 6 seconds, or 2+ places
into the top 3. It stays until they get there. At most 2 at a time, and not in
the first 5 seconds.

Settings are saved in `hachimi/bunnycast.json`. You can also set:

- `teams` and `labels` (player → team), e.g. `"teams": ["Team 1"]`, `"labels": { "Bakushin": "Team 1" }` (easier from the menu)
- `accent`: a colour like `"#ff6fae"`
- `raceFolder`: a different race files folder
- `logoFile`: a different logo file (a name in the hachimi folder, or a full path)

If the menu says **"This race has no new race file"**, the newest file is older
than this race. This can happen when horseACT doesn't save that race type, for
example career races if you turned those off.

## Safety

- **No hooks** with default settings. It only uses Hachimi's interceptor if you
  turn on **Skip ult animations** (see above).
- It doesn't write game memory. It reads a few fields (`RaceManager` →
  `_horseManager` → `_reader` → `_curTime`) on the game's main thread through
  Hachimi's plugin API. Race UI pieces you tick are switched off with Unity's own
  `GameObject.SetActive(false)`, the same kind of switch Hachimi's hide key uses;
  nothing is switched off unless you tick it.
- Game UI hiding only happens for races it has a matching race file for. A race
  it doesn't know (say, a new kind of race horseACT didn't save) is left alone.
- **Safe mode:** if the game closed while a race was on screen, the next session
  starts in safe mode: no UI hiding, no ult skip, no calls into game code (the
  overlay still works). The menu says so; restart the game or press
  **Leave safe mode** to go back to normal.
- **No network use at all.** It only reads horseACT's race files on your PC.
- Hide game UI just presses Hachimi's own hide-UI key for you.

It still runs inside the game like any Hachimi plugin, so it is not zero contact
with the game.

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
  open, an ult cut-in, a pause). It checks the clock, the menu, file loading,
  the game-UI hiding and the ult skip.
- `examples/preview.rs` draws the in-game overlay to an image on the CPU from a
  race file at a chosen time.

## License

[MIT](LICENSE)
