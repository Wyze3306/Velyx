<div align="center">

<img src="assets/icon_with_background.png" width="82" alt="">

# Velyx

**A Minecraft Bedrock launcher for Windows x64, with a customizable in-game client.**

[Download Velyx.exe](https://github.com/Wyze3306/Velyx/releases/latest/download/Velyx.exe) · [Guide en français](docs/DEMARRAGE.md) · [Try the interface](https://wyze3306.github.io/Velyx/) · [Release notes](https://github.com/Wyze3306/Velyx/releases/latest)

[![Build](https://github.com/Wyze3306/Velyx/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/Wyze3306/Velyx/actions/workflows/build.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-7051DE)](LICENSE)

</div>

![Velyx first launch, with a choice of play style and performance priority](docs/images/welcome.png)

## Your first game

1. Install and sign in to a licensed copy of Minecraft Bedrock on Windows. Back up your worlds before changing game versions.
2. Open **Velyx.exe**. The matching client is included. Pick a play style and a performance priority, or click **Passer** to skip.
3. Choose **Continuer**, check the detected game folder, then **Créer l’instance → Jouer**. Leave **Charger Velyx en jeu** on to use your profile.

**Aventure** adds coordinates, a compass, a clock and waypoints. **Duel** shows your crosshair, clicks and keys. **Minimal** keeps the FPS counter. Each style works with all three frame limits.

| Priority | Active window | Background | Menu |
| --- | ---: | ---: | ---: |
| Fluidité | 120 FPS | 30 FPS | 60 FPS |
| Plusieurs fenêtres | 90 FPS | 10 FPS | 30 FPS |
| Autonomie | 60 FPS | 15 FPS | 30 FPS |

Autonomie also caps the game at 40 FPS on battery. A minimised window skips Velyx overlay rendering while retaining the frame limiter. Actual performance varies by hardware and world. Change your choices in **Paramètres → Choisir mon profil**. Existing instances keep their profiles until you choose **Gérer → Utiliser mon profil → Enregistrer**.

## Make it yours

The launcher starts in **Simple** with six quick switches. **Avancé** adds the searchable profile editor, graphics options and a backed-up editor for ten [Patcher](https://github.com/Zwuiix-cmd/patcher) preferences. Patcher is a separate installation. The launcher checks for conflicting profile edits and saves a backup before overwriting a profile.

![Simple mode with frame limits and quick controls](docs/images/simple.png)

In game, press **Insert** for the menu, **Ctrl+K** to search and **F6** to arrange the HUD. There are 64 modules, including 61 saved per profile. Explore frame timing, screen filters, waypoints, screenshots, clip markers, combat feedback and privacy controls. Profiles can switch by server. The theme stays with the client.

### Java animations and colours

- **Modules → Animations Java** imports [Java Motion](packs/velyx-java). Enable it in Minecraft’s global resources for first-person walking, hand and item animations. The optional click timer is visual.
- **Modules → Shaders Java** previews [Soleil](packs/soleil) and [Aurore](packs/aurore) side by side with the original colours. Adjust the intensity and save. Drop a `.fsh`, `.glsl` or `.zip` onto Modules to try your own effect.

![Comparison of original and Aurore colours](docs/images/shaders.png)

Velyx can combine up to eight compatible Java colour passes, including curves, gamma and saturation. Simple effects use a matrix. More complex ones use a sampled 3D colour table on Windows 10 and 11. When a pack contains unsupported stages, you can import the final colour pass alone if it works independently.

This covers a subset of Iris and OptiFine shader packs. Lighting, geometry, depth, time, shadows, reflections and neighbouring pixels are outside the colour importer’s scope. See the [supported inputs and limits](docs/DEMARRAGE.md#shaders-java).

## Play in several windows

Create one instance per session. Select the instances and click **Lancer la sélection** to start up to four at a time. **Épingler** saves a group. **Lancer mon groupe** skips games already running and archived instances.

| Installation | Account and data separation |
| --- | --- |
| UWP | A distinct package identity and local data folder per instance. Requires Windows Developer Mode. |
| Xbox / GDK | Copies under one Windows user can share Xbox state, options and worlds. The experimental [Lancer ensemble](docs/DEMARRAGE.md#lancer-ensemble-sur-xbox--gdk) flow uses one consenting Windows user per instance through `runas /profile`. |

**Never open the same world twice.** Account labels are local. Sign in through Windows and Minecraft and check the gamertag in each window. Gaming Services may require separate interactive Windows sessions. Two running processes alone cannot confirm separate Xbox accounts.

## Compatibility and privacy

- The bundled [compatibility data](assets/signatures/README.md) covers `1.26.44.3`, `1.26.45.1`, `1.26.50.27` and `1.26.51.1`. Other builds can be selected. **[Bedrock 1.26.52](https://github.com/Wyze3306/Velyx/issues/1) and newer versions still need in-game verification.** Automatic perspective currently lacks player state data.
- **Diagnostics → Tester les modules** shows blocked features and exports a local checklist for your build. Automated registry tests cover configuration and lifecycles. Rendering, controls and Xbox sessions need live testing.
- Your library lives in `%APPDATA%\Velyx\launcher.json`. Migration preserves the legacy lists. [Find profiles and restore backups](docs/DEMARRAGE.md#retrouver-les-fichiers). Velyx checks GitHub for updates. The optional `velyx_users` module can send a visible chat message that servers may log. Sending is off by default.
- Check server rules before using combat overlays. Entity markers, hitboxes and tracers can reveal players behind walls. The legacy PvP profile can enable these features. The new Duel preset leaves them off. The reach meter only measures distance.

## Development

[Build and test](docs/BUILDING.md) · [Interface and performance measurements (FR)](docs/EXPERIENCE.md) · [Architecture](docs/ARCHITECTURE.md) · [Historical roadmap](docs/ROADMAP.md)

Rust powers the desktop UI, launch and profile logic, frame pacing, HUD calculations, animation, shader translation and client services. The in-game client still uses C++23 for native integration, DirectX rendering, input, and parts of its UI and modules.

[GPL-3.0](LICENSE) · [Rust dependencies](Cargo.lock) · MinHook (BSD-2-Clause) · nlohmann/json (MIT). Flarial served as a reference. No Flarial code is included.

Minecraft is a trademark of Mojang AB. Velyx is independent of Mojang and Microsoft.
