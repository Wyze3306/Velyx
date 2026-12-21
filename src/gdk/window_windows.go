//go:build windows

// SPDX-License-Identifier: GPL-3.0-only

package main

import (
	"context"
	"fmt"
	"runtime"
	"sync"
	"unsafe"

	"golang.org/x/sys/windows"
)

// The Microsoft sign-in is a system dialog that has to be parented to a window, and its
// callbacks run on the thread that owns that window. A console tool has neither, so
// sign-in brings its own: a small top-level window whose message loop runs on the main
// thread, and a dispatch that runs a function on that thread for the worker waiting on
// the sign-in.

func init() {
	// The window and every call made through dispatch belong to one OS thread, and the
	// main goroutine is the one that pumps it.
	runtime.LockOSThread()
}

var (
	user32   = windows.NewLazySystemDLL("user32.dll")
	gdi32    = windows.NewLazySystemDLL("gdi32.dll")
	ole32    = windows.NewLazySystemDLL("ole32.dll")
	kernel32 = windows.NewLazySystemDLL("kernel32.dll")

	procRegisterClassExW    = user32.NewProc("RegisterClassExW")
	procCreateWindowExW     = user32.NewProc("CreateWindowExW")
	procDefWindowProcW      = user32.NewProc("DefWindowProcW")
	procDestroyWindow       = user32.NewProc("DestroyWindow")
	procShowWindow          = user32.NewProc("ShowWindow")
	procUpdateWindow        = user32.NewProc("UpdateWindow")
	procSetForegroundWindow = user32.NewProc("SetForegroundWindow")
	procGetMessageW         = user32.NewProc("GetMessageW")
	procTranslateMessage    = user32.NewProc("TranslateMessage")
	procDispatchMessageW    = user32.NewProc("DispatchMessageW")
	procPostMessageW        = user32.NewProc("PostMessageW")
	procSendMessageW        = user32.NewProc("SendMessageW")
	procPostQuitMessage     = user32.NewProc("PostQuitMessage")
	procLoadCursorW         = user32.NewProc("LoadCursorW")
	procGetSystemMetrics    = user32.NewProc("GetSystemMetrics")
	procBeginPaint          = user32.NewProc("BeginPaint")
	procEndPaint            = user32.NewProc("EndPaint")
	procGetClientRect       = user32.NewProc("GetClientRect")
	procDrawTextW           = user32.NewProc("DrawTextW")
	procGetStockObject      = gdi32.NewProc("GetStockObject")
	procSelectObject        = gdi32.NewProc("SelectObject")
	procSetBkMode           = gdi32.NewProc("SetBkMode")
	procCoInitializeEx      = ole32.NewProc("CoInitializeEx")
	procCoUninitialize      = ole32.NewProc("CoUninitialize")
	procGetModuleHandleW    = kernel32.NewProc("GetModuleHandleW")
)

const (
	wsOverlappedCaption = 0x00C00000 | 0x00080000 | 0x00020000 // caption, system menu, minimise
	swShow              = 5
	wmDestroy           = 0x0002
	wmClose             = 0x0010
	wmPaint             = 0x000F
	wmRun               = 0x8000 + 1 // WM_APP + 1: run the queued function
	wmFinished          = 0x8000 + 2 // WM_APP + 2: the work is over, close
	colorWindow         = 5
	idcArrow            = 32512
	defaultGuiFont      = 17
	transparent         = 1
	dtCenter            = 0x0001
	dtVCenter           = 0x0004
	dtWordBreak         = 0x0010
	coinitApartment     = 0x2
)

type wndClassEx struct {
	size       uint32
	style      uint32
	wndProc    uintptr
	clsExtra   int32
	wndExtra   int32
	instance   windows.Handle
	icon       windows.Handle
	cursor     windows.Handle
	background windows.Handle
	menuName   *uint16
	className  *uint16
	iconSmall  windows.Handle
}

type point struct{ x, y int32 }

type msg struct {
	hwnd    uintptr
	message uint32
	wParam  uintptr
	lParam  uintptr
	time    uint32
	pt      point
	private uint32
}

type rect struct{ left, top, right, bottom int32 }

type paintStruct struct {
	hdc       uintptr
	erase     int32
	paint     rect
	restore   int32
	incUpdate int32
	reserved  [32]byte
}

// One window at a time, so one set of state. The window procedure is a callback from
// the system and reaches it through here.
var window struct {
	sync.Mutex
	hwnd    uintptr
	text    []uint16
	run     func()
	done    bool
	cancel  context.CancelFunc
	runLock sync.Mutex
}

func wndProc(hwnd, message, wParam, lParam uintptr) uintptr {
	switch message {
	case wmRun:
		window.Lock()
		f := window.run
		window.run = nil
		window.Unlock()
		if f != nil {
			f()
		}
		return 0

	case wmPaint:
		var ps paintStruct
		hdc, _, _ := procBeginPaint.Call(hwnd, uintptr(unsafe.Pointer(&ps)))
		var client rect
		procGetClientRect.Call(hwnd, uintptr(unsafe.Pointer(&client)))
		client.left += 16
		client.right -= 16
		font, _, _ := procGetStockObject.Call(defaultGuiFont)
		procSelectObject.Call(hdc, font)
		procSetBkMode.Call(hdc, transparent)
		window.Lock()
		text := window.text
		window.Unlock()
		if len(text) > 0 {
			procDrawTextW.Call(hdc, uintptr(unsafe.Pointer(&text[0])), ^uintptr(0),
				uintptr(unsafe.Pointer(&client)), dtCenter|dtVCenter|dtWordBreak)
		}
		procEndPaint.Call(hwnd, uintptr(unsafe.Pointer(&ps)))
		return 0

	case wmClose:
		// Closed by hand before the account was chosen: that is a cancellation, and
		// the work notices through its context and finishes on its own.
		window.Lock()
		done, cancel := window.done, window.cancel
		window.Unlock()
		if !done && cancel != nil {
			cancel()
			return 0
		}
		procDestroyWindow.Call(hwnd)
		return 0

	case wmFinished:
		procDestroyWindow.Call(hwnd)
		return 0

	case wmDestroy:
		procPostQuitMessage.Call(0)
		return 0
	}

	result, _, _ := procDefWindowProcW.Call(hwnd, message, wParam, lParam)
	return result
}

// dispatch runs f on the window's thread and returns once it has run. SendMessage is
// synchronous across threads while the target keeps pumping, which is exactly the
// contract the sign-in needs.
func dispatch(f func()) {
	window.runLock.Lock()
	defer window.runLock.Unlock()

	window.Lock()
	hwnd := window.hwnd
	window.run = f
	window.Unlock()

	if hwnd != 0 {
		procSendMessageW.Call(hwnd, wmRun, 0, 0)
	}
}

// runWithWindow shows a small window with a line of text, runs work on a worker
// goroutine with that window and a dispatch onto its thread, and closes the window when
// the work returns. Closing the window first cancels the context the work was given.
func runWithWindow(parent context.Context, title, text string,
	work func(ctx context.Context, hwnd uintptr, dispatch func(func())) error) error {
	ctx, cancel := context.WithCancel(parent)
	defer cancel()

	procCoInitializeEx.Call(0, coinitApartment)
	defer procCoUninitialize.Call()

	instance, _, _ := procGetModuleHandleW.Call(0)
	className, _ := windows.UTF16PtrFromString("VelyxGdkSignIn")
	titleText, _ := windows.UTF16PtrFromString(title)
	body, _ := windows.UTF16FromString(text)
	cursor, _, _ := procLoadCursorW.Call(0, idcArrow)

	class := wndClassEx{
		wndProc:    windows.NewCallback(wndProc),
		instance:   windows.Handle(instance),
		cursor:     windows.Handle(cursor),
		background: windows.Handle(colorWindow + 1),
		className:  className,
	}
	class.size = uint32(unsafe.Sizeof(class))
	if atom, _, err := procRegisterClassExW.Call(uintptr(unsafe.Pointer(&class))); atom == 0 {
		return fmt.Errorf("the sign-in window class could not be registered: %w", err)
	}

	const width, height = 420, 140
	screenWidth, _, _ := procGetSystemMetrics.Call(0)
	screenHeight, _, _ := procGetSystemMetrics.Call(1)

	hwnd, _, err := procCreateWindowExW.Call(0, uintptr(unsafe.Pointer(className)),
		uintptr(unsafe.Pointer(titleText)), wsOverlappedCaption,
		(screenWidth-width)/2, (screenHeight-height)/3, width, height, 0, 0, instance, 0)
	if hwnd == 0 {
		return fmt.Errorf("the sign-in window could not be created: %w", err)
	}

	window.Lock()
	window.hwnd = hwnd
	window.text = body
	window.cancel = cancel
	window.Unlock()

	procShowWindow.Call(hwnd, swShow)
	procUpdateWindow.Call(hwnd)
	procSetForegroundWindow.Call(hwnd)

	result := make(chan error, 1)
	go func() {
		err := work(ctx, hwnd, dispatch)
		window.Lock()
		window.done = true
		window.Unlock()
		result <- err
		procPostMessageW.Call(hwnd, wmFinished, 0, 0)
	}()

	var m msg
	for {
		got, _, _ := procGetMessageW.Call(uintptr(unsafe.Pointer(&m)), 0, 0, 0)
		if int32(got) <= 0 {
			break
		}
		procTranslateMessage.Call(uintptr(unsafe.Pointer(&m)))
		procDispatchMessageW.Call(uintptr(unsafe.Pointer(&m)))
	}

	window.Lock()
	window.hwnd = 0
	window.Unlock()

	return <-result
}
