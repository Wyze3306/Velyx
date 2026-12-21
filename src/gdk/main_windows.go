//go:build windows

// SPDX-License-Identifier: GPL-3.0-only

// velyx-gdk installs a Minecraft GDK package (.msixvc) as a plain folder the launcher
// can build instances from. The package on the Xbox CDN is encrypted; the key comes
// with the licence Microsoft issues to an account that owns the game, so the first
// install asks for that account and every later one reuses it.
//
// The launcher runs it and reads one JSON object per line on stdout:
//
//	velyx-gdk signin  --cache DIR
//	velyx-gdk status  --cache DIR [--picture file.png]
//	velyx-gdk install --cache DIR [--market US] package.msixvc new-output-directory
//
// It stops cleanly when its standard input closes: a Microsoft window left behind by a
// program that was killed stays on the screen.
//
// status is what LeviLauncher does right after a sign-in, and an install depends on it:
// it asks Microsoft for the licence of the product as the Store currently sells it and
// keeps the keys that come back, which is what install then unlocks the package with.
// Asked for the downloaded package's own content ID instead, the licence service can
// answer that an account which owns the game is not entitled to it.
//
// Everything that talks to Microsoft is LeviLauncher's (internal/levi, GPL-3.0-only);
// see NOTICE.md. What is here is the command line and the window the Microsoft sign-in
// needs to belong to.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/signal"
	"strconv"
	"time"

	"velyx/gdk/internal/levi/nativeinstall"
	"velyx/gdk/internal/levi/xbox"
)

var out = json.NewEncoder(os.Stdout)

func emit(event string, fields map[string]any) {
	line := map[string]any{"event": event}
	for key, value := range fields {
		line[key] = value
	}
	_ = out.Encode(line)
}

func fail(code string, err error) {
	fields := map[string]any{"code": code}
	if err != nil {
		fields["detail"] = err.Error()
	}
	emit("error", fields)
	os.Exit(1)
}

func usage() {
	fmt.Fprintln(os.Stderr, "usage: velyx-gdk signin  --cache DIR")
	fmt.Fprintln(os.Stderr, "       velyx-gdk status  --cache DIR [--picture file.png]")
	fmt.Fprintln(os.Stderr, "       velyx-gdk install --cache DIR [--market US] package.msixvc new-output-directory")
	os.Exit(2)
}

func main() {
	if len(os.Args) < 2 {
		usage()
	}

	ctx, cancel := signal.NotifyContext(context.Background(), os.Interrupt)
	defer cancel()
	go func() {
		_, _ = io.Copy(io.Discard, os.Stdin)
		cancel()
	}()

	switch os.Args[1] {
	case "signin":
		flags := flag.NewFlagSet("signin", flag.ExitOnError)
		cache := flags.String("cache", "", "account cache directory")
		_ = flags.Parse(os.Args[2:])
		if *cache == "" || flags.NArg() != 0 {
			usage()
		}
		signIn(ctx, *cache)

	case "status":
		flags := flag.NewFlagSet("status", flag.ExitOnError)
		cache := flags.String("cache", "", "account cache directory")
		picture := flags.String("picture", "", "where to write the account's gamer picture")
		_ = flags.Parse(os.Args[2:])
		if *cache == "" || flags.NArg() != 0 {
			usage()
		}
		status(ctx, *cache, *picture)

	case "install":
		flags := flag.NewFlagSet("install", flag.ExitOnError)
		cache := flags.String("cache", "", "account cache directory")
		market := flags.String("market", "US", "two-letter Store market")
		_ = flags.Parse(os.Args[2:])
		if *cache == "" || flags.NArg() != 2 {
			usage()
		}
		install(ctx, *cache, *market, flags.Arg(0), flags.Arg(1))

	default:
		usage()
	}
}

// signIn shows the Microsoft sign-in over a window of its own and keeps the
// choice in the cache, where every later install finds it without asking again.
func signIn(ctx context.Context, cache string) {
	ctx, cancel := context.WithTimeout(ctx, 10*time.Minute)
	defer cancel()

	err := runWithWindow(ctx, "Velyx - Microsoft account",
		"Choose the Microsoft account that owns Minecraft.",
		func(ctx context.Context, hwnd uintptr, dispatch func(func())) error {
			return nativeinstall.SignInSharedAccount(ctx, cache, hwnd, dispatch)
		})
	if err != nil {
		fail(nativeinstall.AuthErrorCode(err), err)
	}
	emit("signed_in", nil)
}

// status names the account signed in and says, per channel, whether Microsoft
// grants it the game: "authorized", "trial", "not_entitled" or "error". The keys of an
// authorized channel are cached for install on the way.
func status(ctx context.Context, cache, picture string) {
	if err := nativeinstall.RestoreSharedAccount(ctx, cache); err != nil {
		fail(nativeinstall.AuthErrorCode(err), err)
	}

	xuid, err := xbox.GetLocalUserId()
	if err != nil {
		fail(nativeinstall.AuthErrorCode(err), err)
	}
	gamertag, _ := xbox.GetLocalUserGamertag()
	id := strconv.FormatUint(xuid, 10)

	licenses := nativeinstall.CheckGameLicenses(ctx, cache, id)

	// Only a picture: failing to fetch it says nothing about the account.
	if picture != "" {
		if png, err := xbox.GetLocalUserGamerPicture(208); err == nil && len(png) > 0 {
			_ = os.WriteFile(picture, png, 0o600)
		}
	}

	emit("account", map[string]any{
		"gamertag": gamertag, "xuid": id,
		"release": licenses.Release, "preview": licenses.Preview,
		"release_refusal": licenses.ReleaseRefusal, "preview_refusal": licenses.PreviewRefusal,
	})
}

func install(ctx context.Context, cache, market, source, target string) {
	var last time.Time
	report, err := nativeinstall.Install(ctx, source, target, nativeinstall.Options{
		CacheDir:           cache,
		Market:             market,
		RequireFullLicense: true,
		Progress: func(p nativeinstall.Progress) {
			// Forty thousand files report one by one; the launcher redraws a bar, not
			// a log, and a few updates a second are all it can show.
			if now := time.Now(); now.Sub(last) >= 150*time.Millisecond || p.Current >= p.Total {
				last = now
				emit("progress", map[string]any{"current": p.Current, "total": p.Total, "file": p.File})
			}
		},
	})
	if err != nil {
		code := "ERR_NATIVE_MSIXVC"
		var native *nativeinstall.Error
		if errors.As(err, &native) {
			code = native.Code
		}
		if errors.Is(err, context.Canceled) {
			code = "ERR_CANCELED"
		}
		fail(code, err)
	}

	emit("done", map[string]any{
		"output": report.OutputDir, "files": report.FileCount, "bytes": report.Bytes,
		"license": report.LicenseType,
	})
}
