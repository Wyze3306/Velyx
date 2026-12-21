//! A checklist of human observations. Availability and enablement are separate
//! from a test result: neither can silently turn into a successful test.
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};

const STEPS: &[(&str, &CStr)] = &[
    (
        "clickgui",
        c"Open the menu, close it and check mouse control.",
    ),
    ("hud_editor", c"Move the clock, then reopen the editor."),
    ("onboarding", c"Check the initial setup on a new instance."),
    (
        "notifications",
        c"Switch profile and check the notification.",
    ),
    ("fps", c"Check the counter updates while moving."),
    ("cps", c"Click both buttons separately, then stop."),
    ("clock", c"Compare the time with your Windows clock."),
    ("coordinates", c"Walk one block and compare your position."),
    ("direction", c"Turn halfway and check the compass."),
    ("speed", c"Walk then stop, check the return to zero."),
    ("ping", c"Check the latency in a private session."),
    ("memory", c"Compare memory use with Task Manager."),
    ("ip_display", c"Check the display on a private server."),
    ("afk_timer", c"Stand still, then check movement resets it."),
    (
        "session_stats",
        c"Walk and check distance and elapsed time.",
    ),
    ("stopwatch", c"Start, stop and reset the timer."),
    ("keystrokes", c"Press a movement key, then release it."),
    (
        "frame_stability",
        c"Change the FPS target and compare the percentage.",
    ),
    ("fps_graph", c"Check that new samples scroll into view."),
    (
        "server_monitor",
        c"Watch latency update in a private session.",
    ),
    ("armour", c"Equip and remove a helmet to compare."),
    (
        "privacy_mode",
        c"Check that selected personal details disappear.",
    ),
    (
        "streamer_mode",
        c"Check the chat filter with a private test word.",
    ),
    (
        "performance_mode",
        c"Force the mode on and compare the effects.",
    ),
    ("battery_mode", c"Compare the frame cap on battery and AC."),
    ("accessibility", c"Enlarge the text, then restore it."),
    ("screen_filters", c"Adjust saturation, then restore it."),
    (
        "screenshot_mode",
        c"Take a capture in a test world and inspect it.",
    ),
    ("benchmark", c"Wait for the result after the countdown."),
    ("playtime", c"Compare total time after a minute of play."),
    (
        "custom_hit_color",
        c"Check the selected tint on a hit in a test world.",
    ),
    ("damage_tint", c"Check the tint after taking damage."),
    ("clip_markers", c"Add a marker and check its timestamp."),
    (
        "velyx_users",
        c"Check badges with a consenting friend in private.",
    ),
    ("menu_hint", c"Check the hint against your menu shortcut."),
    ("zoom", c"Hold the key and check release restores the view."),
    ("fov_changer", c"Adjust the field of view, then restore it."),
    (
        "java_dynamic_fov",
        c"Sprint then walk to compare the field of view.",
    ),
    (
        "sens_multiplier",
        c"Compare the same mouse motion at two settings.",
    ),
    (
        "toggle_sprint",
        c"Check sprint starts and stops in a test world.",
    ),
    ("toggle_sneak", c"Crouch and stand up with the shortcut."),
    (
        "free_look",
        c"Look around, then release and check orientation.",
    ),
    ("snap_look", c"Compare the turn with the selected angle."),
    (
        "cinematic_camera",
        c"Compare camera motion with smoothing on and off.",
    ),
    (
        "auto_perspective",
        c"Check the view changes on the chosen action.",
    ),
    (
        "null_movement",
        c"Check opposite movement keys in a test world.",
    ),
    ("hitboxes", c"Check that the box follows a moving mob."),
    ("nametags", c"Move away and check the displayed distance."),
    ("tracers", c"Follow the line to a moving mob."),
    ("target_hud", c"Check the health of the selected target."),
    ("radar", c"Turn around and check that the radar rotates."),
    ("hit_marker", c"Check the marker appears briefly on a hit."),
    (
        "reach",
        c"Compare the distance of two hits in a test world.",
    ),
    (
        "low_health",
        c"Check the alert below your health threshold.",
    ),
    (
        "crosshair",
        c"Change the shape and check the centre of the screen.",
    ),
    (
        "frame_limiter",
        c"Switch windows and compare both frame caps.",
    ),
    (
        "presentation",
        c"Check frame pacing with your selected sync mode.",
    ),
    (
        "process_tuner",
        c"Check priority and its restoration in Task Manager.",
    ),
    ("system_monitor", c"Compare CPU use with Task Manager."),
    (
        "overlay_cost",
        c"Compare the drawing cost with more HUD items.",
    ),
    (
        "fullbright",
        c"Compare the same dark spot with it on and off.",
    ),
    (
        "waypoints",
        c"Create a test marker, move away and check distance.",
    ),
    (
        "chat_macros",
        c"Check a test shortcut in a private world only.",
    ),
    ("coord_tools", c"Copy your position and compare it locally."),
    (
        "debug_overlay",
        c"Press F3 and compare one line with its own module.",
    ),
    ("mouse_strokes", c"Draw a circle with the mouse, then stop."),
    ("goal", c"Add one to your count and restart the client."),
    ("break_reminder", c"Check the card in the HUD editor."),
    (
        "combo_counter",
        c"Land three hits on a mob, then wait for the end.",
    ),
    (
        "hit_sound",
        c"Play the preview, then hit a mob in a test world.",
    ),
    (
        "death_waypoint",
        c"Die in a test world and check the marker.",
    ),
    ("chat_mentions", c"Have a friend say your name in private."),
    ("chat_log", c"Receive a line of chat and open today's file."),
];

fn step(id: &str) -> &'static CStr {
    STEPS
        .iter()
        .find_map(|&(key, text)| (key == id).then_some(text))
        .unwrap_or(c"Test in a private world.")
}

/// # Safety
/// Pass a valid NUL-terminated module ID. The result has static storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_test_step(id: *const c_char) -> *const c_char {
    if id.is_null() {
        return std::ptr::null();
    }
    step(unsafe { CStr::from_ptr(id) }.to_str().unwrap_or_default()).as_ptr()
}

// Export only the fields needed to compare builds. Never copy a complete client
// or profile document into a report that a player might choose to share.
fn report(input: &Value) -> Option<Value> {
    let mut counts = json!({"pending":0,"passed":0,"failed":0,"blocked":0});
    let mut modules = serde_json::Map::new();
    for row in input["rows"].as_array()? {
        let id = row["id"].as_str()?;
        if id.is_empty() || modules.contains_key(id) {
            return None;
        }
        let observation = row["observation"]
            .as_str()
            .filter(|s| matches!(*s, "passed" | "failed"))
            .unwrap_or("pending");
        let reason = row["reason"].as_str()?;
        let status = if reason.is_empty() {
            observation
        } else {
            "blocked"
        };
        counts[status] = json!(counts[status].as_u64()? + 1);
        modules.insert(
            id.to_owned(),
            json!({
                "step": step(id).to_str().ok()?, "observation":observation, "status":status,
                "reason":reason, "enabled":row["enabled"].as_bool()?,
            }),
        );
    }
    Some(json!({
        "formatVersion":1, "source":"manual",
        "gameVersion":input["gameVersion"].as_str()?,
        "clientVersion":input["clientVersion"].as_str()?,
        "capturedAtMs":input["capturedAtMs"].as_u64()?,
        "moduleCount":modules.len(), "summary":counts, "modules":modules,
    }))
}

/// # Safety
/// Pass a valid NUL-terminated JSON snapshot. Free a non-null result once
/// with velyx_free_profile, using the same Rust allocator.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_module_report(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    std::panic::catch_unwind(|| {
        let data = serde_json::from_slice(unsafe { CStr::from_ptr(input) }.to_bytes()).ok()?;
        Some(CString::new(report(&data)?.to_string()).ok()?.into_raw())
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn each_profile_and_interface_module_has_a_specific_step() {
        let catalog: Vec<Value> = serde_json::from_str(include_str!("../modules.json")).unwrap();
        let mut ids = BTreeSet::from(["clickgui", "onboarding", "hud_editor"]);
        for entry in &catalog {
            assert!(ids.insert(entry["id"].as_str().unwrap()));
        }
        assert_eq!(ids.len(), STEPS.len());
        for (id, text) in STEPS {
            assert!(ids.remove(id));
            assert!(!text.is_empty());
        }
    }

    #[test]
    fn only_observed_results_count_and_running_is_not_a_pass() {
        let mut input = json!({
            "gameVersion":"1.0", "clientVersion":"2.0", "capturedAtMs":123,
            "account":"private", "rows":[
                {"id":"clock","reason":"","enabled":true, "secret":"private"},
                {"id":"fps","reason":"","enabled":false,"observation":"passed"},
                {"id":"memory","reason":"","enabled":true,"observation":"failed"},
                {"id":"zoom","reason":"needs game","enabled":true,"observation":"passed"}
            ]
        });
        let result = report(&input).unwrap();
        assert_eq!(
            result["summary"],
            json!({"pending":1,"passed":1,"failed":1,"blocked":1})
        );
        assert_eq!(result["modules"]["zoom"]["observation"], "passed");
        assert_eq!(result["modules"]["zoom"]["status"], "blocked");
        assert!(!result.to_string().contains("private"));
        input["rows"][2]["id"] = json!("clock");
        assert!(report(&input).is_none());
        assert!(unsafe { velyx_module_report(std::ptr::null()) }.is_null());
        assert!(unsafe { velyx_module_report(c"invalid".as_ptr()) }.is_null());
    }
}
