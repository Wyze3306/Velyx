//! Frame pacing, per-process preferences and HUD sampling. Each native module
//! owns its own zero-initialized state. No global mutable clock or timer.
#![cfg(any(windows, test))]

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Limits {
    game: i32,
    background: i32,
    menu: i32,
    battery: i32,
    match_display: bool,
    precise: bool,
}

impl Limits {
    fn target(self, focused: bool, display: i32) -> i32 {
        let window = if !focused && self.background > 0 {
            self.background
        } else if self.menu > 0 {
            self.menu
        } else if self.match_display && display > 1 {
            display
        } else {
            self.game
        };
        match (window > 0, self.battery > 0) {
            (true, true) => window.min(self.battery),
            (true, false) => window,
            (false, _) => self.battery.max(0),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Wait {
    Present,
    Sleep(u32),
    Spin,
}

// Windows may oversleep. Cap the requested sleep to keep even a 1 FPS
// background window responsive to focus changes. Only the foreground can
// request a short busy wait, bounded to the final quarter millisecond.
fn wait(remaining: i64, rate: i64, precise: bool) -> Wait {
    if precise && remaining <= rate / 4000 {
        Wait::Spin
    } else {
        Wait::Sleep((remaining.saturating_mul(1000) / rate).clamp(1, 32) as u32)
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Schedule {
    deadline: i64,
    fps: i32,
    focused: bool,
}

impl Schedule {
    fn step(&mut self, now: i64, rate: i64, fps: i32, focused: bool, precise: bool) -> Wait {
        if fps <= 0 || rate <= 0 {
            *self = Self::default();
            return Wait::Present;
        }
        let period = (rate / i64::from(fps)).max(1);
        let remaining = self.deadline.saturating_sub(now);
        // Changing focus or cap starts a fresh interval. Ordinary jitter is
        // absorbed by the clock, but don't try to catch up a missed interval.
        if self.fps != fps || self.focused != focused || remaining <= -period {
            self.deadline = now.saturating_add(period);
            self.fps = fps;
            self.focused = focused;
        } else if remaining <= 0 {
            self.deadline = self.deadline.saturating_add(period);
        } else {
            return wait(remaining, rate, focused && precise);
        }
        Wait::Present
    }
}

fn cpu_percent(busy_100ns: u64, elapsed: i64, rate: i64, processors: u32) -> f32 {
    if elapsed <= 0 || rate <= 0 {
        return 0.;
    }
    let elapsed_100ns = 1e7 * elapsed as f64 / rate as f64;
    let capacity = elapsed_100ns * f64::from(processors.max(1));
    (100. * busy_100ns as f64 / capacity).clamp(0., 100.) as f32
}

#[repr(C)]
#[derive(Default)]
pub struct Overlay {
    micros: f32,
    share: f32,
    severity: u8,
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_overlay_cost(
    previous: f32,
    elapsed: i64,
    rate: i64,
    dt: f32,
    speed: f32,
) -> Overlay {
    let micros = if dt.is_finite() && dt > 0. && rate > 0 && elapsed >= 0 {
        let sample = (elapsed as f64 / rate as f64 * 1e6) as f32;
        previous + (sample - previous) * (1. - (-speed * dt).exp())
    } else {
        previous
    };
    Overlay {
        micros,
        share: if dt > 1e-6 { micros / (dt * 1e4) } else { 0. },
        severity: u8::from(micros > 2000.) + u8::from(micros > 5000.),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_video_memory_warning(used: u64, budget: u64, warn: i32) -> u8 {
    if budget == 0 {
        return 0;
    }
    let share = 100. * used as f64 / budget as f64;
    u8::from(share >= f64::from(warn) - 15.) + u8::from(share >= f64::from(warn))
}

// Never enlarge the process's original CPU set or pin a single-core machine
// to an empty mask. Zero means the requested restriction is unavailable.
fn restricted_mask(original: usize, cores: &[(u8, usize)]) -> usize {
    let Some((best, _)) = cores.iter().max_by_key(|(class, _)| *class) else {
        return 0;
    };
    if cores.iter().all(|(class, _)| class == best) {
        return 0;
    }
    cores
        .iter()
        .filter(|(class, _)| class == best)
        .fold(0, |mask, (_, group)| mask | group)
        & original
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        mem::{offset_of, size_of},
        ptr,
        sync::LazyLock,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HWND, INVALID_HANDLE_VALUE},
        Graphics::Gdi::*,
        Media::{timeBeginPeriod, timeEndPeriod},
        System::{
            Diagnostics::ToolHelp::*,
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            SystemInformation::*,
            Threading::*,
        },
        UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
        },
    };

    static RATE: LazyLock<i64> = LazyLock::new(|| {
        let mut rate = 0;
        unsafe { QueryPerformanceFrequency(&mut rate) };
        rate
    });

    fn ticks() -> i64 {
        let mut now = 0;
        unsafe { QueryPerformanceCounter(&mut now) };
        now
    }

    fn focused(window: HWND) -> bool {
        let front = unsafe { GetForegroundWindow() };
        if front.is_null() {
            return false;
        }
        if !window.is_null() {
            // The foreground application frame may own a UWP child window.
            return window == front || unsafe { GetAncestor(window, GA_ROOT) == front };
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(front, &mut pid);
            pid == GetCurrentProcessId()
        }
    }

    fn refresh_rate(window: HWND) -> i32 {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // MONITORINFOEXW extends MONITORINFO. Pass the address of the whole
        // allocation, as Windows writes the appended display name too.
        unsafe {
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
            let name = if GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0 {
                info.szDevice.as_ptr()
            } else {
                ptr::null()
            };
            if EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) != 0 {
                return mode.dmDisplayFrequency as i32;
            }
        }
        0
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Timer {
        wanted: bool,
        raised: bool,
    }

    impl Timer {
        fn set(&mut self, wanted: bool) -> bool {
            if wanted != self.wanted {
                self.wanted = wanted;
                if wanted {
                    self.raised = unsafe { timeBeginPeriod(1) == 0 };
                } else if self.raised {
                    unsafe { timeEndPeriod(1) };
                    self.raised = false;
                }
            }
            self.raised
        }
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Pacer {
        schedule: Schedule,
        next_check: u64,
        refresh: i32,
        timer: Timer,
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn velyx_pace(state: &mut Pacer, window: HWND, limits: Limits) -> i32 {
        if (limits.game <= 0 && limits.battery <= 0) || *RATE <= 0 {
            state.timer.set(false);
            *state = Pacer::default();
            return 0;
        }
        if limits.match_display {
            let now = unsafe { GetTickCount64() };
            if now >= state.next_check {
                state.refresh = refresh_rate(window);
                state.next_check = now.saturating_add(1000);
            }
        }
        let mut foreground = focused(window);
        loop {
            let fps = limits.target(foreground, state.refresh);
            let precise = state.timer.set(foreground && limits.battery <= 0) && limits.precise;
            let now = ticks();
            if now <= 0 {
                return fps;
            }
            match state.schedule.step(now, *RATE, fps, foreground, precise) {
                Wait::Present => return fps,
                Wait::Spin => std::hint::spin_loop(),
                Wait::Sleep(ms) => {
                    unsafe { Sleep(ms) };
                    foreground = focused(window);
                }
            }
        }
    }

    fn performance_cores(original: usize) -> usize {
        let mut bytes = 0;
        unsafe {
            GetLogicalProcessorInformationEx(RelationProcessorCore, ptr::null_mut(), &mut bytes)
        };
        if bytes == 0 || bytes > 1024 * 1024 {
            return 0;
        }
        // The returned records are variable-sized. Only consume checked,
        // single-group PROCESSOR_RELATIONSHIP prefixes of the data.
        let mut storage = vec![0u64; (bytes as usize).div_ceil(8)];
        let data = storage.as_mut_ptr().cast::<u8>();
        if unsafe {
            GetLogicalProcessorInformationEx(RelationProcessorCore, data.cast(), &mut bytes)
        } == 0
            || bytes as usize > storage.len() * 8
        {
            return 0;
        }
        let mut cores = Vec::new();
        let mut offset = 0;
        let prefix = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
        while offset < bytes as usize {
            let left = bytes as usize - offset;
            if left < prefix + size_of::<PROCESSOR_RELATIONSHIP>() {
                return 0;
            }
            // SAFETY: the OS returned this prefix within the initialized
            // allocation. Records may not occupy a full union-sized slot.
            let (size, core) = unsafe {
                let p = data.add(offset);
                let size = p
                    .add(offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size))
                    .cast::<u32>()
                    .read_unaligned();
                let core = p
                    .add(prefix)
                    .cast::<PROCESSOR_RELATIONSHIP>()
                    .read_unaligned();
                (size as usize, core)
            };
            if size > left
                || size < prefix + size_of::<PROCESSOR_RELATIONSHIP>()
                || core.GroupCount != 1
                || core.GroupMask[0].Group != 0
            {
                return 0;
            }
            cores.push((core.EfficiencyClass, core.GroupMask[0].Mask));
            offset += size;
        }
        restricted_mask(original, &cores)
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Tuner {
        original_mask: usize,
        original_priority: u32,
        timer: Timer,
        priority_changed: bool,
        mask_changed: bool,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Changes {
        priority: bool,
        affinity: bool,
        timer: bool,
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn velyx_tune_process(
        state: &mut Tuner,
        priority: u8,
        affinity: u8,
        high_resolution: bool,
        window: HWND,
    ) -> Changes {
        let mut changes = Changes::default();
        // Changes are confined to this process and are never applied without
        // a known, restorable initial value.
        let process = unsafe { GetCurrentProcess() };
        if priority != 0 && state.original_priority == 0 {
            state.original_priority = unsafe { GetPriorityClass(process) };
        }
        let target = match priority {
            1 => ABOVE_NORMAL_PRIORITY_CLASS,
            2 => HIGH_PRIORITY_CLASS,
            _ => state.original_priority,
        };
        if state.original_priority != 0
            && (priority != 0 || state.priority_changed)
            && unsafe { SetPriorityClass(process, target) } != 0
        {
            state.priority_changed = target != state.original_priority;
            changes.priority = priority != 0;
            if !state.priority_changed {
                state.original_priority = 0;
            }
        }
        if affinity != 0
            && state.original_mask == 0
            && unsafe { GetActiveProcessorGroupCount() == 1 }
        {
            let mut mask = 0;
            let mut system = 0;
            if unsafe { GetProcessAffinityMask(process, &mut mask, &mut system) } != 0 {
                state.original_mask = mask;
            }
        }
        if state.original_mask != 0 {
            let selected = match affinity {
                1 => performance_cores(state.original_mask),
                2 => state.original_mask & !1,
                _ => 0,
            };
            let mask = if selected == 0 {
                state.original_mask
            } else {
                selected
            };
            if (selected != 0 || state.mask_changed)
                && unsafe { SetProcessAffinityMask(process, mask) } != 0
            {
                state.mask_changed = mask != state.original_mask;
                changes.affinity = selected != 0;
            }
            if !state.mask_changed {
                state.original_mask = 0;
            }
        }
        changes.timer = state.timer.set(high_resolution && focused(window));
        changes
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn velyx_tune_timer(state: &mut Tuner, window: HWND, battery: bool) {
        state.timer.set(!battery && focused(window));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn velyx_trim_idle_memory() {
        unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Monitor {
        last_sample: i64,
        last_busy: u64,
        cpu: f32,
        ram: f32,
        threads: u32,
    }

    fn thread_count() -> u32 {
        // Only snapshot threads if the user shows the thread count.
        unsafe {
            let pid = GetCurrentProcessId();
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return 0;
            }
            let mut entry = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            let mut count = 0;
            let mut next = Thread32First(snapshot, &mut entry);
            while next != 0 {
                if entry.th32OwnerProcessID == pid {
                    count += 1;
                }
                next = Thread32Next(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
            count
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn velyx_sample_process(
        state: &mut Monitor,
        interval: f32,
        cpu: bool,
        ram: bool,
        threads: bool,
    ) -> bool {
        let now = ticks();
        let elapsed = now.saturating_sub(state.last_sample);
        if state.last_sample != 0 && elapsed < (interval * *RATE as f32) as i64 {
            return false;
        }
        let process = unsafe { GetCurrentProcess() };
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if cpu
            && unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) }
                != 0
        {
            let time =
                |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            let busy = time(kernel).saturating_add(time(user));
            if state.last_busy != 0 {
                let mut info = SYSTEM_INFO::default();
                unsafe { GetSystemInfo(&mut info) };
                state.cpu = cpu_percent(
                    busy.saturating_sub(state.last_busy),
                    elapsed,
                    *RATE,
                    info.dwNumberOfProcessors,
                );
            }
            state.last_busy = busy;
        } else {
            state.cpu = 0.;
            state.last_busy = 0;
        }
        if ram {
            let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let mut counters = PROCESS_MEMORY_COUNTERS {
                cb: size,
                ..Default::default()
            };
            if unsafe { K32GetProcessMemoryInfo(process, &mut counters, size) } != 0 {
                state.ram = counters.WorkingSetSize as f32 / (1 << 30) as f32;
            }
        }
        state.threads = if threads { thread_count() } else { 0 };
        state.last_sample = now;
        true
    }

    const _: () = {
        assert!(size_of::<Pacer>() == 32);
        assert!(size_of::<Tuner>() == 16);
        assert!(size_of::<Monitor>() == 32);
        assert!(size_of::<Limits>() == 20);
        assert!(size_of::<Overlay>() == 12);
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: i64 = 1_000_000;

    #[test]
    fn one_limit_for_game_menu_background_and_battery() {
        let mut limits = Limits::default();
        assert_eq!(limits.target(true, 0), 0);
        limits.battery = 60;
        assert_eq!(limits.target(true, 0), 60);
        limits.game = 120;
        assert_eq!(limits.target(true, 0), 60);
        limits.battery = 0;
        assert_eq!(limits.target(true, 0), 120);
        limits.match_display = true;
        assert_eq!(limits.target(true, 1), 120);
        assert_eq!(limits.target(true, 144), 144);
        limits.menu = 30;
        limits.background = 15;
        assert_eq!(limits.target(true, 144), 30);
        limits.battery = 60;
        assert_eq!(limits.target(false, 144), 15);
        limits.background = 0;
        assert_eq!(limits.target(false, 144), 30);
    }

    #[test]
    fn sleep_slices_are_bounded_and_background_never_spins() {
        assert_eq!(wait(RATE, RATE, false), Wait::Sleep(32));
        assert_eq!(wait(1, RATE, false), Wait::Sleep(1));
        assert_eq!(wait(251, RATE, true), Wait::Sleep(1));
        assert_eq!(wait(250, RATE, true), Wait::Spin);
        let mut clock = Schedule::default();
        assert_eq!(clock.step(0, RATE, 1, false, true), Wait::Present);
        assert_eq!(clock.step(RATE - 1, RATE, 1, false, true), Wait::Sleep(1));
    }

    #[test]
    fn focus_resets_deadline_and_small_oversleep_is_absorbed() {
        let mut clock = Schedule::default();
        assert_eq!(clock.step(0, RATE, 1, false, false), Wait::Present);
        assert_eq!(clock.step(100, RATE, 1, false, false), Wait::Sleep(32));
        assert_eq!(clock.deadline, RATE);
        assert_eq!(clock.step(32_100, RATE, 100, true, true), Wait::Present);
        assert_eq!(clock.deadline, 42_100);
        assert_eq!(clock.step(35_100, RATE, 100, true, true), Wait::Sleep(7));
        assert_eq!(clock.step(42_800, RATE, 100, true, true), Wait::Present);
        assert_eq!(clock.deadline, 52_100);
        assert_eq!(clock.step(43_000, RATE, 50, true, true), Wait::Present);
        assert_eq!(clock.deadline, 63_000);
        assert_eq!(clock.step(44_000, RATE, 50, false, false), Wait::Present);
        assert_eq!(clock.deadline, 64_000);
    }

    #[test]
    fn long_stall_and_disabling_do_not_accumulate_catch_up_frames() {
        let mut clock = Schedule::default();
        let mut step = |now, fps| {
            let action = clock.step(now, RATE, fps, false, false);
            (action, clock.deadline)
        };
        assert_eq!(step(44_000, 50), (Wait::Present, 64_000));
        assert_eq!(step(101_000, 50), (Wait::Present, 121_000));
        assert_eq!(step(110_000, 50), (Wait::Sleep(11), 121_000));
        assert_eq!(step(200_000, 50), (Wait::Present, 220_000));
        assert_eq!(step(201_000, 0), (Wait::Present, 0));
        assert_eq!(step(202_000, 50), (Wait::Present, 222_000));
    }

    #[test]
    fn restricts_only_heterogeneous_cpu_groups_within_original_mask() {
        assert_eq!(restricted_mask(15, &[]), 0);
        assert_eq!(restricted_mask(15, &[(1, 3), (1, 12)]), 0);
        assert_eq!(restricted_mask(15, &[(1, 1), (0, 2), (1, 12)]), 13);
        assert_eq!(restricted_mask(7, &[(0, 3), (1, 12)]), 4);
        assert_eq!(restricted_mask(3, &[(0, 3), (1, 12)]), 0);
    }

    #[test]
    fn resource_usage_accounts_for_units_cores_and_missing_samples() {
        assert_eq!(cpu_percent(10_000_000, RATE, RATE, 4), 25.);
        assert_eq!(cpu_percent(20_000_000, RATE, RATE, 1), 100.);
        assert_eq!(cpu_percent(1, 0, RATE, 0), 0.);
        assert_eq!(velyx_video_memory_warning(500, 0, 85), 0);
        assert_eq!(velyx_video_memory_warning(70, 100, 85), 1);
        assert_eq!(velyx_video_memory_warning(85, 100, 85), 2);
        let cost = velyx_overlay_cost(3000., 3000, RATE, 0.01, 6.);
        assert_eq!(cost.micros, 3000.);
        assert_eq!(cost.share, 30.);
        assert_eq!(cost.severity, 1);
        let bad = velyx_overlay_cost(6000., 3000, 0, 0., 6.);
        assert_eq!(bad.micros, 6000.);
        assert_eq!(bad.share, 0.);
        assert_eq!(bad.severity, 2);
    }
}
