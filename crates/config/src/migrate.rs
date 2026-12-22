//! Files of older versions of the old program (its migrateConfig and upgradeSetup).

use crate::KeyValues;
use std::path::Path;

const VERSION: &str = "version_pseudo";
/// The last step there is. A file with it is left alone, here and by the old program.
const LAST_STEP: &str = "20260704120000";

const RENAMED: &[(&str, &str)] = &[
    ("casystem_display", "infobar_casystem_display"),
    ("casystem_dotmatrix", "infobar_casystem_dotmatrix"),
    ("casystem_frame", "infobar_casystem_frame"),
    ("screen_StartX_lcd", "screen_StartX_a_0"),
    ("screen_StartY_lcd", "screen_StartY_a_0"),
    ("screen_EndX_lcd", "screen_EndX_a_0"),
    ("screen_EndY_lcd", "screen_EndY_a_0"),
    ("screen_StartX_crt", "screen_StartX_b_0"),
    ("screen_StartY_crt", "screen_StartY_b_0"),
    ("screen_EndX_crt", "screen_EndX_b_0"),
    ("screen_EndY_crt", "screen_EndY_b_0"),
    ("timing.infobar_movieplayer", "timing.infobar_media_video"),
    ("ci_clock", "ci_clock_0"),
    ("ci_save_pincode", "ci_save_pincode_0"),
    ("ci_pincode", "ci_pincode_0"),
    ("ci_ignore_messages", "ci_ignore_messages_0"),
];

pub(crate) fn migrate(file: &mut KeyValues) {
    for (from, to) in RENAMED {
        file.rename(from, to);
    }
    margins(file);
    steps(file);
}

/// There was a set of margins for each of two OSD sizes; the one for 1280x720 is left.
fn margins(file: &mut KeyValues) {
    let from_1080 = file.get("osd_resolution") == Some("1");
    for side in ["StartX", "StartY", "EndX", "EndY"] {
        for preset in ["a", "b"] {
            let large = format!("screen_{side}_{preset}_1");
            if from_1080 && let Some(v) = file.get(&large).and_then(|text| text.parse::<i32>().ok()) {
                let v = i64::from(v);
                let small = if side.starts_with("End") { ((v + 1) * 2 + 1) / 3 - 1 } else { (v * 2 + 1) / 3 };
                file.set(&format!("screen_{side}_{preset}_0"), &small.to_string());
            }
            file.remove(&large);
        }
    }
    file.remove("osd_resolution");
}

fn steps(file: &mut KeyValues) {
    let version = file.get(VERSION).unwrap_or_default().to_owned();
    if version.as_str() >= LAST_STEP {
        return;
    }
    let before = |step: &str| version.as_str() < step;
    if before("20210331000000") {
        if let Some(preset) = file.get("screen_preset") {
            let other = if preset == "0" { "1" } else { "0" };
            file.set("screen_preset", other);
        }
        for side in ["StartX", "StartY", "EndX", "EndY"] {
            for old in ["crt_0", "crt_1", "lcd_0", "lcd_1"] {
                file.remove(&format!("screen_{side}_{old}"));
            }
        }
    }
    if before("20210702230000") {
        file.remove("infobar_cn");
    }
    if before("20211209230000") {
        file.remove("bouquetlist_mode");
    }
    if before("20220114220000") {
        file.remove("weather_country");
    }
    if before("20220130200000") {
        if file.get("ttx_font_file").is_some_and(|font| Path::new(font).exists()) {
            file.rename("ttx_font_file", "font_file_monospace");
        }
        file.remove("ttx_font_file");
    }
    if before("20220506230000") {
        if matches!(file.get("channellist_epgtext_align_right"), Some(right) if right != "false" && right != "0") {
            file.set("channellist_epgtext_alignment", "2");
        }
        file.remove("channellist_epgtext_align_right");
    }
    if before("20221129210000") {
        file.remove("glcd_weather_curr_x_position");
        file.remove("glcd_weather_next_x_position");
    }
    if before("20240405210000") {
        file.rename("youtube_dev_id", "youtube_api_key");
    }
    if let Some(real) = file.get("shutdown_real") {
        let selected = if matches!(real, "false" | "0") { "0" } else { "1" };
        file.set("power_off_selected", selected);
    }
    file.set(VERSION, LAST_STEP);
}
