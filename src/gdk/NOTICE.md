# velyx-gdk

`internal/levi` is taken from [LeviLauncher](https://github.com/LiteLDev/LeviLauncher)
at commit `8e9afa6` (2026-09-22): the packages `nativeinstall`, `xbox`,
`xbox/winrt/core` and `xbox/winrt/credentials`. They are licensed
GPL-3.0-only by their authors. Their import paths are rewritten to live in this
module, and a few changes are marked "Velyx:" where they are made:

- `xbox/wam_windows.go`: sign-in no longer goes through the Windows accounts pane
  (`xbox/wam_picker_windows.go` and `processinfo` are gone with it). The shell
  closes that pane by itself on some machines, LeviLauncher issues #130 and #142.
  A sign-in started from a window also always shows the Microsoft sign-in UI,
  where LeviLauncher first lets Windows answer with the account it is signed in
  with, which leaves no way to pick another one. When Windows is used with a local
  account there is no such account, and the provider closes its window at once. The
  request is then repeated for a new account.
- `nativeinstall/entitlements_windows.go`: a refused or failed licence check keeps
  what the licensing service said, so the launcher can log it.

They are what installs a Minecraft GDK package: the Microsoft account sign-in
through the Windows account manager, the Store licence for that account, and the
decryption and extraction of the `.msixvc`. The licence is only issued to an
account that owns the game, and nothing here works without one.

The rest of this directory (`main_windows.go`, `window_windows.go`) is Velyx's, under
the same licence: the command line the launcher runs, and the window the account
picker needs a parent in.
