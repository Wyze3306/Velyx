<div align="center">

# Velyx

A Rust launcher and an optional in-game utility client for Minecraft Bedrock on Windows x64.

**[Guide de démarrage en français](docs/DEMARRAGE.md)** · **[Build and test](docs/BUILDING.md)**

[![build](https://github.com/Wyze3306/Velyx/actions/workflows/build.yml/badge.svg)](https://github.com/Wyze3306/Velyx/actions/workflows/build.yml)
[![licence](https://img.shields.io/badge/licence-GPL--3.0-3DDC84)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024-3DDC84)](Cargo.toml)
[![C++23](https://img.shields.io/badge/C%2B%2B-23-0B1F17)](CMakeLists.txt)

**[wyze3306.github.io/Velyx](https://wyze3306.github.io/Velyx/)**

</div>

This branch builds a single `Velyx.exe`. Rust powers the French desktop interface, instance management, launching, profile resolution, frame pacing, HUD and session statistics, themes, animations, camera movement, combat feedback, waypoints, chat filtering and test reports. The in-game renderer, hooks and remaining module implementations use C++23. The launcher includes its own matching DLL. Minecraft must already be installed and licensed.

![Group selection with sample instances](docs/images/instances.png)

## Simple and advanced modes

Start in **Simple**. Choose a Bedrock installation and press **Jouer**. The first launch shows the shortcuts in one screen. **Modules** offers six switches and three frame rate presets. The multi-instance preset targets up to 90 FPS in the active game and 10 FPS in background windows. Actual FPS depend on the machine and game. Enable the Velyx client in each instance that uses these profiles.

![Quick module and performance controls](docs/images/simple.png)

Switch to **Avancé** for all profile options, detailed Windows preferences and the optional Patcher editor. Light and dark themes are independent of the mode.

## Running more than one game

1. Add optional labels in **Comptes**, then create one instance per session in **Instances**. Select a detected source or enter a readable folder that contains `Minecraft.Windows.exe` and its game manifest.
2. Use **Avancé → Gérer** to select a different startup profile if needed. Disable **Charger Velyx en jeu** for a plain Bedrock test. Save before launching.
3. Select the instances and click **Lancer la sélection**. The launcher starts up to four at a time and reports the result separately for each. Check the gamertag in each game window. **Épingler** saves a group of two or more instances. **Lancer mon groupe** skips running and archived instances.

| Installation | Launch path | Account and data separation |
| --- | --- | --- |
| UWP | A distinct loose package identity and Windows activation for each instance. Requires Windows Developer Mode. | Each registered package has its own local data. Sign in through the game. |
| Xbox / GDK | Run the instance's game executable in its own directory, including packages that declare `GameLaunchHelper.exe`. | Games under one Windows user can share Xbox state, worlds and options. **Comptes → Jouer à plusieurs** uses Windows `runas /profile` for one opted-in GDK instance per user. |

To try separate Windows profiles, choose and save **Mon instance** in **Comptes** under each existing Windows user. Sign into Xbox in the game as each user. Close the other launchers. Enter up to three other Windows account names in the first launcher and save. **Lancer ensemble** asks Windows for each sign-in and checks that distinct game processes remain active together. Windows users are compared by SID, including aliases. See the [walkthrough](docs/DEMARRAGE.md#lancer-ensemble-sur-xbox--gdk).

**Never open the same world twice.** The launcher stores labels and playtime locally. Microsoft authentication belongs to the game and Windows. A label cannot select or guarantee a different Xbox session. Gaming Services may require a separate interactive Windows sign-in. Real-game concurrency needs validation on your build, especially [Xbox 1.26.52](https://github.com/Wyze3306/Velyx/issues/1).

The first save imports the legacy account and instance lists into `%APPDATA%/Velyx/launcher.json` and leaves the original files in place. Profiles, configuration, logs and screenshots are separate for each instance. GDK uses `clients/<id>` and UWP uses the registered package’s `LocalState/Velyx` folder. Archiving retains the game files.

## What it does

**In game.** The client supports English and a French translation table
(`assets/lang/fr.json`) you can pick from the menu. Adding a language means adding
a file. The menu has a fuzzy search over every module and every setting (`Ctrl+K`
opens it directly on the search), a HUD editor with grid snapping, alignment
guides and element groups, a live theme editor and a notification centre.

**Profiles.** A profile holds the modules and the HUD layout. The look of the
interface belongs to the client and stays the same whatever profile is active.
Four profiles come with it (Global, PvP, Performance, Survival). You can keep
restore points and export a profile or a theme as one line of text to send to a
friend.

**64 registered modules.** The launcher exposes 61 profile modules and their 901 settings. The three interface modules are managed in game. Movement and camera, HUD readouts, a crosshair designer,
accessibility options, screen filters (colour blindness aids included),
screenshots with a thumbnail gallery, clip markers, a benchmark, and privacy and
streamer modes are included.

*Combat.* Hitboxes over players and mobs in four styles, nametags with health,
tracers, a target card with a health bar that trails the damage you just dealt, a
radar that turns with you, a hit marker with a streak counter, a reach readout,
and a low health warning around the edge of the screen.

*Performance.* A frame limiter that paces against the clock and can use a lower
cap when the window is in the background, process tuning (priority, performance
cores, 1 ms timer), a system monitor for processor, memory and video memory, and
an overlay cost readout that shows how many microseconds Velyx itself takes per
frame.

*The rest.* Fullbright done with the overlay's colour matrix instead of touching
the game, waypoints that stay visible at the edge of the screen, chat macros,
coordinates you can copy or post in chat with one key, and a badge next to other
people who use Velyx.

In **Avancé**, the **Modules** tab searches both module names and settings. Changes are saved for the selected instance and profile. Save or discard them before switching. The editor keeps a backup of an existing profile and detects concurrent changes on disk.

![Module editor with sample configuration](docs/images/modules.png)

**Patcher settings.** The advanced editor reads and writes the ten preferences in the shared `patcherconf.json` used by [Patcher](https://github.com/Zwuiix-cmd/patcher/tree/037bd8f536dbe791089e4aaf12988039f0f3ca38). It backs up changes, checks values and supports restore. Import the Fullbright toggle for Velyx’s own filter or apply reduced camera motion to existing Bedrock options. Other Patcher effects require a separate compatible installation. The launcher does not bundle Patcher.

**Other Velyx users.** There is no server listing them and no account to create.
Velyx finds them in two ways. On a server, a client posts one line in the chat a
few seconds after joining. Other Velyx clients read it, hide it so nobody sees it,
and reply once if they have not posted yet. Instances running on your own machine
find each other through a local file, so nothing is sent at all. Everyone found
this way gets a badge before their name in the chat and on their nametag.

Velyx also writes a crash report that names the module that was running, checks
GitHub for new releases, and walks you through a short setup the first time.

**Java Motion.** Import the [original resource pack](packs/velyx-java) from **Modules → Animations Java** and enable it under Minecraft’s global resources. It supplies first-person arm, item and walk animations. The separate client preset adds a click timer and an interpolated sprint FOV when supported. The timer is visual and does not change hit timing.

**In-game checklist.** In a private test world, open **Diagnostics → Test modules**. Every module has its own check. The report in the instance’s `logs` directory records manual observations, blocked modules and untested items together with client and game versions. No module passes automatically.

## Compatibility

Available features depend on the exact Bedrock executable. The client checks the version and reports missing game data in Diagnostics. The launcher also lists module requirements. The registry test verifies configuration and lifecycles. Rendering, input and game-specific functionality still need to be tested in Bedrock.

The optional pack from Velyx v0.0.1 is limited to versions `1.26.44.3`, `1.26.45.1`, `1.26.50.27` and `1.26.51.1`. A custom pack takes precedence. Version `1.26.52` is outside that list. Automatic perspective is currently unavailable because the player state flags are missing. See [pack locations](assets/signatures/README.md).

## Where the line is

No killaura, no aim assist, no auto clicker, no fly, no reach extension, no
automation of any kind. Velyx does not play for you and does not change what the
server receives. The reach readout only measures your hits, it does not make them
longer. Each module lists what it touches (network, files, synthetic input, game
memory, clipboard, system) and the menu shows it before you turn the module on.

Only one module sends anything: `velyx_users` posts a single chat line when you
join a server. The server logs it like any other message, and players without
Velyx see it as plain text. The module is off by default, sending and listening
are two separate settings, and you can turn sending off and still see the others.

The Combat category does show information the game does not give you. Velyx
cannot read the world's collision, so it cannot know if an entity is behind a
wall: hitboxes, nametags and tracers are drawn from the entity's position, visible
or not. In multiplayer that is a real advantage, and servers that care about it
will treat it as one. None of it is on until you enable it, or pick the PvP
profile which does. The range and entity filters let you limit it to what you
actually want.

## Docs

[Building](docs/BUILDING.md) ·
[Architecture](docs/ARCHITECTURE.md) ·
[Roadmap](docs/ROADMAP.md)

Licensed under [GPL-3.0](LICENSE). No Flarial code was copied. That project is
AGPL-3.0 and was only used as a reference for which game functions a Bedrock
client needs to reach. Native dependencies include MinHook (BSD-2-Clause) and
nlohmann/json (MIT). Rust dependencies are recorded in [Cargo.lock](Cargo.lock).

Minecraft is a trademark of Mojang AB. Velyx is not affiliated with or endorsed
by Mojang or Microsoft.
