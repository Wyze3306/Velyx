<div align="center">

<img src="assets/icon_with_background.png" width="82" alt="">

# Velyx

**A Minecraft Bedrock launcher for Windows x64, with a customisable in-game client.**

[Download Velyx.exe](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx.exe) · [Injector](#client-only) · [French guide](docs/DEMARRAGE.md) · [Interactive demo](https://wyze3306.github.io/Velyx/#launcher) · [Release notes](https://github.com/Wyze3306/Velyx/releases/latest)

[![Build](https://github.com/Wyze3306/Velyx/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/Wyze3306/Velyx/actions/workflows/build.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-7051DE)](LICENSE)

</div>

![Velyx home page with example instances, favourite servers and the latest backup](docs/images/en/home.png)

## Your first game

New installations start in English. You can choose French on the welcome screen or switch later in **Settings → Launcher language**. The language of new in-game profiles has its own setting. Existing profiles keep their names and preferences.

1. You need a Microsoft account that owns Minecraft for Windows. Velyx starts from the copy on your computer, or [downloads the version you pick](#any-version-of-the-game). Back up your worlds before changing game versions.
2. Open **Velyx.exe**. The matching client is included. Choose a play style and a performance priority, or select **Skip**.
3. Select **Continue**, check the detected version or choose **Download a version**, then **Create instance → Play**. Leave **Load Velyx in game** on to use your profile.

![First launch, with a choice of play style and performance priority](docs/images/en/welcome.png)

**Adventure** adds coordinates, a compass, a clock and waypoints. **Duel** shows your crosshair, clicks and keys. **Minimal** keeps the FPS counter. Each style works with all three frame limits.

| Priority | Active window | Background | Menu |
| --- | ---: | ---: | ---: |
| Smooth | 120 FPS | 30 FPS | 60 FPS |
| Multi-window | 90 FPS | 10 FPS | 30 FPS |
| Battery saver | 60 FPS | 15 FPS | 30 FPS |

Battery saver also caps the game at 40 FPS on battery. A minimised window skips Velyx overlay rendering while retaining the frame limiter. Actual performance varies by hardware and world. Change your choices in **Settings → Choose my profile**. Existing instances keep their profiles until you choose **Manage → Use my profile → Save**.

### Any version of the game

In **New instance**, open **Download a version** and pick one. The list covers every Xbox / GDK release since 1.21.120, and the Preview versions behind a switch. Versions covered by Velyx are marked. In **Advanced** mode, **Manage → Change version** does the same for an existing instance.

![New instance page with a version to download and an example account](docs/images/en/download.png)

- Microsoft only gives the key to the game files to an account that bought Minecraft. **Sign in** opens Microsoft’s own window. Velyx never sees your password.
- A version is about 2 GB. Allow 6 GB of free space. You can cancel or close Velyx at any time, and the download continues from there the next time.
- The files come from Microsoft’s Xbox servers. Velyx checks the package while unpacking it, then Microsoft’s signature on the game itself.
- Each instance keeps its own files. You can remove a downloaded version without losing the instances made from it.

### Client only

Prefer your usual Minecraft install, without the launcher? Download [Velyx-Injector.exe](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx-Injector.exe) and [Velyx.dll](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx.dll) into the same folder. Open the game, then select **Inject**. The injector does nothing else. The DLL carries its own fonts, translations and compatibility data, and works with other injectors too.

Turn on **Inject as soon as Minecraft opens** to leave it running. For scripts, `Velyx-Injector.exe --inject --wait 60` waits for the game, injects and exits.

## Everything in one place

The launcher opens on **Home**. One button starts your last game. Your first two servers and your latest backup sit right below it. Press **Ctrl+K** anywhere to find a page, start an instance or join a server.

### Servers

Keep your favourites and see who is online before you start the game. **Play** opens Minecraft and joins the server. This works with Xbox / GDK instances, from a closed game. For UWP instances, copy the address and join from the game.

![Servers page with example servers and live player counts](docs/images/en/servers.png)

### Worlds

Back up a world in one click, or turn on **Back up before each launch** and forget about it. Backups are ordinary `.mcworld` files. **Restore as a copy** adds the backup next to your world, which is never replaced. Velyx only removes older automatic backups. The ones you make stay until you delete them.

![Worlds page with an example world and its backup](docs/images/en/worlds.png)

### Play time

See today, the last 7 days, your total and your longest streak, for each instance. Everything is measured on your computer and stays there.

![Play time page with example data](docs/images/en/playtime.png)

## Make it yours

![In-game menu, shown over a test scene](docs/images/en/ingame.png)


The launcher starts in **Simple** with six quick switches. **Advanced** adds the searchable profile editor, graphics options and a backed-up editor for ten [Patcher](https://github.com/Zwuiix-cmd/patcher) preferences. Patcher is a separate installation. The launcher checks for conflicting profile edits and saves a backup before overwriting a profile.

![Simple mode with frame limits and quick controls](docs/images/en/simple.png)

In game, press **Insert** for the menu, **Ctrl+K** to search and **F6** to arrange the HUD. There are 73 modules, including 70 saved per profile. Press **F3** for the debug overlay. Explore frame timing, screen filters, waypoints, screenshots, clip markers, combat feedback and privacy controls. Profiles can switch by server. The theme stays with the client.

### Java animations and colours

- **Modules → Java animations → Import pack** imports [Java Motion](packs/velyx-java). Enable it in Minecraft’s global resources for first-person walking, hand and item animations. The optional click timer is visual.
- **Modules → Java Shaders** previews [Soleil](packs/soleil) and [Aurore](packs/aurore) side by side with the original colours. Adjust the intensity and save. Drop a `.fsh`, `.glsl` or `.zip` onto Modules to try your own effect.

![Comparison of original and Aurore colours](docs/images/en/shaders.png)

Velyx can combine up to eight compatible Java colour passes, including curves, gamma and saturation. Simple effects use a matrix. More complex ones use a sampled 3D colour table on Windows 10 and 11. When a pack contains unsupported stages, you can import the final colour pass alone if it works independently.

This covers a subset of Iris and OptiFine shader packs. Lighting, geometry, depth, time, shadows, reflections and neighbouring pixels are outside the colour importer’s scope. [Preview the filters](https://wyze3306.github.io/Velyx/#shaders) or read the [format guide in French](docs/DEMARRAGE.md#shaders-java).

## Play in several windows

Create one instance per session. Select the instances and click **Launch selected** to start up to four at a time. **Pin** saves a group. **Launch group** skips games already running and archived instances.

| Installation | Account and data separation |
| --- | --- |
| UWP | A distinct package identity and local data folder per instance. Requires Windows Developer Mode. |
| Xbox / GDK | Copies under one Windows user can share Xbox state, options and worlds. The experimental **Launch together** option uses one consenting Windows user per instance through `runas /profile`. |

For Xbox / GDK, set up each Windows user in **Accounts → Multiple Xbox accounts**. Use **Launch together** only after each user has signed in to the game. [Detailed setup in French](docs/DEMARRAGE.md#lancer-ensemble-sur-xbox--gdk).

**Never open the same world twice.** Account labels are local. Sign in through Windows and Minecraft and check the gamertag in each window. Gaming Services may require separate interactive Windows sessions. Two running processes alone cannot confirm separate Xbox accounts.

## Compatibility and privacy

- The bundled [compatibility data](assets/signatures/README.md) covers `1.26.44.3`, `1.26.45.1`, `1.26.50.27` and `1.26.51.1`. Other builds can be selected. **[Bedrock 1.26.52](https://github.com/Wyze3306/Velyx/issues/1) and newer versions still need in-game verification.** Automatic perspective currently lacks player state data.
- **Diagnostics → Test modules** shows blocked features and exports a local checklist for your build. Automated registry tests cover configuration and lifecycles. Rendering, controls and Xbox sessions need live testing.
- Your library lives in `%APPDATA%\Velyx\launcher.json`. Migration preserves the legacy lists. [Find profiles and restore backups (FR)](docs/DEMARRAGE.md#retrouver-les-fichiers). Velyx checks GitHub for updates. The version list comes from [GdkLinks](https://github.com/MinecraftBedrockArchiver/GdkLinks) when you open it. Your Microsoft account is only used to download a version, and stays encrypted in your Windows profile. It contacts a server for its player count only if you added it to **Servers**, while the list is on screen. The optional `velyx_users` module can send a visible chat message that servers may log. Sending is off by default. The optional `chat_log` module saves the chat you receive to `chat` in the client's folder, on your computer only.
- Check server rules before using combat overlays. Entity markers, hitboxes and tracers can reveal players behind walls. The legacy PvP profile can enable these features. The new Duel preset leaves them off. The reach meter only measures distance.

## Development

[Build and test](docs/BUILDING.md) · [Interface and performance measurements (FR)](docs/EXPERIENCE.md) · [Architecture](docs/ARCHITECTURE.md) · [Historical roadmap](docs/ROADMAP.md)

Rust powers the desktop UI, launch and profile logic, frame pacing, HUD calculations, animation, shader translation and client services. The in-game client still uses C++23 for native integration, DirectX rendering, input, and parts of its UI and modules.

[GPL-3.0](LICENSE) · [Rust dependencies](Cargo.lock) · [LeviLauncher](src/gdk/NOTICE.md) (GPL-3.0, sign-in and unpacking of downloaded versions) · MinHook (BSD-2-Clause) · nlohmann/json (MIT). Flarial served as a reference. No Flarial code is included.

Minecraft is a trademark of Mojang AB. Velyx is independent of Mojang and Microsoft.
