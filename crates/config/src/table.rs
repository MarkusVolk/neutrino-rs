//! Every setting on its own. Themes, keys, secrets and numbered lists are not here: they have modules of their own.

use crate::{Bool, Choice, Int, Kind, Setting, Text};

macro_rules! settings {
    ($($(#[$doc:meta])* $name:ident: $type:ident = $key:literal, $label:expr, $kind:expr;)*) => {
        $($(#[$doc])* pub const $name: $type = $type(&Setting { key: $key, label: $label, kind: $kind });)*
        pub const ALL: &[&Setting] = &[$($name.0),*];
    };
}

settings! {
    // lcd4l_support
    LCD4L_SUPPORT: Choice = "lcd4l_support", Some("lcd4l_support"), Kind::Choice { default: 0, values: &[(0, "lcd4l_support_off"), (1, "lcd4l_support_auto"), (2, "lcd4l_support_on")] };
    LCD4L_LOGODIR: Text = "lcd4l_logodir", Some("lcd4l_logodir"), Kind::Text { default: "/media/record/logos" };
    LCD4L_DISPLAY_TYPE: Choice = "lcd4l_display_type", Some("lcd4l_display_type"), Kind::Choice { default: 0, values: &[(0, "PEARL320x240"), (1, "SAMSUNG800x480"), (2, "SAMSUNG800x600"), (3, "SAMSUNG1024x600"), (4, "VUSOLO4K480x320"), (5, "PNG800x480"), (6, "PNG800x600"), (7, "PNG1024x600")] };
    LCD4L_CONVERT: Bool = "lcd4l_convert", Some("lcd4l_convert"), Kind::Bool { default: true };

    // lcd4l_display_type_setup
    LCD4L_SKIN: Choice = "lcd4l_skin", Some("lcd4l_skin"), Kind::Choice { default: 0, values: &[(0, "lcd4l_skin_0"), (1, "lcd4l_skin_1"), (2, "lcd4l_skin_2"), (3, "lcd4l_skin_3"), (4, "lcd4l_skin_4"), (100, "lcd4l_skin_100")] };
    LCD4L_SKIN_RADIO: Bool = "lcd4l_skin_radio", Some("lcd4l_skin_radio"), Kind::Bool { default: false };
    LCD4L_BRIGHTNESS: Int = "lcd4l_brightness", Some("lcd4l_brightness"), Kind::Int { default: 7, min: 1, max: 100 };
    LCD4L_BRIGHTNESS_STANDBY: Int = "lcd4l_brightness_standby", Some("lcd4l_brightness_standby"), Kind::Int { default: 3, min: 1, max: 100 };

    // mainsettings.video
    /// Number of a video mode of libstb-hal; the box knows which it has and which is its default.
    VIDEO_MODE: Choice = "video_Mode", Some("videomenu.videomode"), Kind::Choice { default: 7, values: &[(0, "NTSC"), (1, "SECAM"), (2, "PAL"), (3, "480p"), (4, "576p"), (5, "720p 60 Hz"), (6, "1080i 60 Hz"), (7, "720p 50 Hz"), (8, "1080i 50 Hz"), (9, "1080p 30 Hz"), (10, "1080p 24 Hz"), (11, "1080p 25 Hz"), (12, "Auto"), (13, "1080p 50 Hz"), (14, "1080p 60 Hz"), (15, "1080p 23.97 Hz"), (16, "1080p 29.97 Hz"), (17, "2160p 24 Hz"), (18, "2160p 25 Hz"), (19, "2160p 30 Hz"), (20, "2160p 50 Hz"), (21, "2160p 60 Hz")] };
    VIDEO_FORMAT: Choice = "video_Format", Some("videomenu.videoformat"), Kind::Choice { default: 3, values: &[(1, "videomenu.videoformat_43"), (2, "videomenu.videoformat_149"), (3, "videomenu.videoformat_169"), (6, "videomenu.videoformat_1610"), (5, "videomenu.videoformat_219")] };
    VIDEO_43MODE: Choice = "video_43mode", Some("videomenu.43mode"), Kind::Choice { default: 1, values: &[(0, "videomenu.panscan"), (1, "videomenu.letterbox"), (2, "videomenu.fullscreen"), (3, "videomenu.panscan2")] };

    PIP_CORNER: Choice = "pip_corner", Some("pip.corner"), Kind::Choice { default: 0, values: &[(0, "pip.top_left"), (1, "pip.top_right"), (2, "pip.bottom_right"), (3, "pip.bottom_left")] };
    /// Its width, in percent of the screen.
    PIP_SIZE: Int = "pip_size", Some("pip.size"), Kind::Int { default: 25, min: 15, max: 50 };

    // videomenu.hdmi_cec
    HDMI_CEC_MODE: Choice = "hdmi_cec_mode", Some("videomenu.hdmi_cec_mode"), Kind::Choice { default: 0, values: &[(0, "videomenu.hdmi_cec_mode_off"), (3, "videomenu.hdmi_cec_mode_tuner"), (1, "videomenu.hdmi_cec_mode_recorder")] };
    HDMI_CEC_VIEW_ON: Bool = "hdmi_cec_view_on", Some("videomenu.hdmi_cec_view_on"), Kind::Bool { default: false };
    HDMI_CEC_STANDBY: Bool = "hdmi_cec_standby", Some("videomenu.hdmi_cec_standby"), Kind::Bool { default: false };
    HDMI_CEC_WAKEUP: Bool = "hdmi_cec_wakeup", Some("videomenu.hdmi_cec_wakeup"), Kind::Bool { default: false };
    HDMI_CEC_SLEEP: Bool = "hdmi_cec_sleep", Some("videomenu.hdmi_cec_sleep"), Kind::Bool { default: false };
    HDMI_CEC_VOLUME: Choice = "hdmi_cec_volume", Some("videomenu.hdmi_cec_volume"), Kind::Choice { default: 0, values: &[(0, "videomenu.hdmi_cec_vol_off"), (1, "videomenu.hdmi_cec_vol_audiosystem"), (2, "videomenu.hdmi_cec_vol_tv")] };

    // Remembered, not set by the viewer
    CURRENT_VOLUME: Int = "current_volume", None, Kind::Int { default: 75, min: 0, max: 100 };
    CHANNEL_MODE: Choice = "channel_mode", None, Kind::Choice { default: 0, values: &[(0, "favourites"), (1, "providers"), (2, "web"), (3, "satellites"), (4, "all")] };
    CHANNEL_MODE_RADIO: Choice = "channel_mode_radio", None, Kind::Choice { default: 0, values: &[(0, "favourites"), (1, "providers"), (2, "web"), (3, "satellites"), (4, "all")] };
    POWER_OFF_SELECTED: Choice = "power_off_selected", None, Kind::Choice { default: 0, values: &[(0, "standby"), (1, "shutdown"), (2, "reboot")] };
    /// Films on a wall of covers, not in a list.
    MOVIEBROWSER_WALL: Bool = "moviebrowser_wall", None, Kind::Bool { default: false };
    KEYBOARD_LAYOUT: Text = "keyboard_layout", None, Kind::Text { default: "" };
    LAST_WEBTV_DIR: Text = "last_webtv_dir", None, Kind::Text { default: "/etc/neutrino/webtv" };
    LAST_WEBRADIO_DIR: Text = "last_webradio_dir", None, Kind::Text { default: "/etc/neutrino/plugins/webradio" };
    BACKUP_DIR: Text = "backup_dir", None, Kind::Text { default: "/media/record" };
    ADZAP_ZAP_BACK_PERIOD: Int = "adzap_zapBackPeriod", Some("adzap.switchback"), Kind::Int { default: 180, min: 60, max: 7200 };
    MOVIEPLAYER_REPEAT_ON: Choice = "movieplayer_repeat_on", None, Kind::Choice { default: 0, values: &[(0, "off"), (1, "track"), (2, "all")] };
    FILEBROWSER_SORTMETHOD: Choice = "filebrowser_sortmethod", None, Kind::Choice { default: 1, values: &[(0, "filebrowser.sort.name"), (1, "filebrowser.sort.namedirsfirst"), (2, "filebrowser.sort.type"), (3, "filebrowser.sort.date"), (4, "filebrowser.sort.size")] };
    CHANNELLIST_SORT_MODE: Choice = "channellist_sort_mode", None, Kind::Choice { default: 0, values: &[(0, "name"), (1, "transponder"), (2, "satellite"), (3, "channel number")] };

    // mainsettings.audio
    CURRENT_VOLUME_STEP: Int = "current_volume_step", Some("audiomenu.volume_step"), Kind::Int { default: 5, min: 1, max: 25 };
    START_VOLUME: Int = "start_volume", Some("audiomenu.volume_start"), Kind::Int { default: -1, min: -1, max: 100 };
    AUDIO_VOLUME_PERCENT_AC3: Int = "audio_volume_percent_ac3", Some("audiomenu.volume_adjustment_ac3"), Kind::Int { default: 100, min: 0, max: 100 };
    AUDIO_VOLUME_PERCENT_PCM: Int = "audio_volume_percent_pcm", Some("audiomenu.volume_adjustment_pcm"), Kind::Int { default: 100, min: 0, max: 100 };
    AUDIO_OUTPUT: Choice = "audio_output", Some("audiomenu.output"), Kind::Choice { default: 1, values: &[(0, "audiomenu.hdmi_dd_auto"), (1, "HDMI"), (2, "S/PDIF"), (3, "Analog"), (4, "USB"), (5, "Bluetooth")] };
    AUDIO_DOLBY_DIGITAL: Bool = "audio_DolbyDigital", Some("audiomenu.dolbydigital"), Kind::Bool { default: true };

    // zapitsetup.head
    CHANNEL_MODE_INITIAL: Choice = "channel_mode_initial", Some("zapitsetup.channelmode"), Kind::Choice { default: 0, values: &[(-1, "channellist.remember"), (0, "channellist.favs"), (1, "channellist.provs"), (3, "channellist.sats"), (4, "channellist.head")] };
    CHANNEL_MODE_INITIAL_RADIO: Choice = "channel_mode_initial_radio", Some("zapitsetup.channelmode_radio"), Kind::Choice { default: 0, values: &[(-1, "channellist.remember"), (0, "channellist.favs"), (1, "channellist.provs"), (3, "channellist.sats"), (4, "channellist.head")] };
    USELASTCHANNEL: Bool = "uselastchannel", Some("zapitsetup.last_use"), Kind::Bool { default: true };

    // miscsettings.channellist
    MAKE_HD_LIST: Bool = "make_hd_list", Some("channellist.make_hdlist"), Kind::Bool { default: false };
    MAKE_NEW_LIST: Bool = "make_new_list", Some("channellist.make_newlist"), Kind::Bool { default: true };
    MAKE_REMOVED_LIST: Bool = "make_removed_list", Some("channellist.make_removedlist"), Kind::Bool { default: true };
    MAKE_WEBRADIO_LIST: Bool = "make_webradio_list", Some("channellist.make_webradiolist"), Kind::Bool { default: true };
    MAKE_WEBTV_LIST: Bool = "make_webtv_list", Some("channellist.make_webtvlist"), Kind::Bool { default: true };
    KEEP_CHANNEL_NUMBERS: Bool = "keep_channel_numbers", Some("channellist.keep_numbers"), Kind::Bool { default: false };
    SHOW_EMPTY_FAVORITES: Bool = "show_empty_favorites", Some("channellist.show_empty_favs"), Kind::Bool { default: false };
    ZAP_CYCLE: Bool = "zap_cycle", Some("extra.zap_cycle"), Kind::Bool { default: true };
    ENABLE_SDT: Choice = "enable_sdt", Some("miscsettings.channellist_enablesdt"), Kind::Choice { default: 1, values: &[(0, "channellist.enablesdt_off"), (1, "channellist.enablesdt_on"), (2, "channellist.enablesdt_on_extended")] };
    CHANNELLIST_ADDITIONAL: Choice = "channellist_additional", Some("channellist.additional"), Kind::Choice { default: 1, values: &[(0, "channellist.additional_off"), (1, "channellist.additional_on"), (2, "channellist.additional_on_minitv")] };
    CHANNELLIST_EPGTEXT_ALIGNMENT: Choice = "channellist_epgtext_alignment", Some("miscsettings.channellist_epgtext_alignment"), Kind::Choice { default: 0, values: &[(0, "channellist.epgtext_align_left_middle"), (1, "channellist.epgtext_align_left_bottom"), (2, "channellist.epgtext_align_right_middle"), (3, "channellist.epgtext_align_right_bottom")] };
    CHANNELLIST_FOOT: Choice = "channellist_foot", Some("channellist.foot"), Kind::Choice { default: 1, values: &[(0, "channellist.foot_freq"), (1, "channellist.foot_next"), (2, "channellist.foot_off")] };
    CHANNELLIST_NEW_ZAP_MODE: Choice = "channellist_new_zap_mode", Some("channellist.new_zap_mode"), Kind::Choice { default: 0, values: &[(0, "channellist.new_zap_mode_off"), (1, "channellist.new_zap_mode_allow"), (2, "channellist.new_zap_mode_active")] };
    CHANNELLIST_NUMERIC_ADJUST: Bool = "channellist_numeric_adjust", Some("channellist.numeric_adjust"), Kind::Bool { default: false };
    CHANNELLIST_SHOW_INFOBOX: Bool = "channellist_show_infobox", Some("channellist.show_infobox"), Kind::Bool { default: true };
    CHANNELLIST_SHOW_NUMBERS: Bool = "channellist_show_numbers", Some("channellist.show_channelnumber"), Kind::Bool { default: true };
    CHANNELLIST_SHOW_RES_ICON: Bool = "channellist_show_res_icon", Some("channellist.show_res_icon"), Kind::Bool { default: false };

    // mainsettings.lcd
    LCD_INFO_LINE: Choice = "lcd_info_line", Some("lcd_info_line"), Kind::Choice { default: 0, values: &[(0, "lcd_info_line_channelname"), (1, "lcd_info_line_clock")] };
    LCD_SCROLL: Bool = "lcd_scroll", Some("lcdmenu.scroll_repeats"), Kind::Bool { default: true };
    LCD_NOTIFY_RCLOCK: Bool = "lcd_notify_rclock", Some("lcdmenu.notify_rclock"), Kind::Bool { default: true };

    // hdd_settings
    HDD_SLEEP: Choice = "hdd_sleep", Some("hdd_sleep"), Kind::Choice { default: 120, values: &[(0, "options.off"), (60, "hdd_5min"), (120, "hdd_10min"), (240, "hdd_20min"), (241, "hdd_30min"), (242, "hdd_60min")] };
    HDD_NOISE: Choice = "hdd_noise", Some("hdd_noise"), Kind::Choice { default: 254, values: &[(0, "options.off"), (128, "hdd_slow"), (190, "hdd_middle"), (254, "hdd_fast")] };

    // Only in the file
    HDD_RECORD_UUID: Text = "hdd_record_uuid", None, Kind::Text { default: "" };
    HDD_RECORD_AUTO: Bool = "hdd_record_auto", None, Kind::Bool { default: true };
    EPG_SCAN_RESCAN: Int = "epg_scan_rescan", None, Kind::Int { default: 24, min: 1, max: 999 };
    RECORDING_CHOOSE_DIRECT_REC_DIR: Choice = "recording_choose_direct_rec_dir", None, Kind::Choice { default: 0, values: &[(0, "never ask"), (1, "recording directory of a network share"), (2, "choose a directory")] };
    SHUTDOWN_TIMER_RECORD_TYPE: Bool = "shutdown_timer_record_type", None, Kind::Bool { default: false };
    STREAMING_DECRYPTMODE: Bool = "streaming_decryptmode", None, Kind::Bool { default: true };
    STARTCHANNELTV_ID: Int = "startchanneltv_id", None, Kind::Int { default: 0, min: i64::MIN, max: i64::MAX };
    STARTCHANNELRADIO_ID: Int = "startchannelradio_id", None, Kind::Int { default: 0, min: i64::MIN, max: i64::MAX };

    // miscsettings.infobar
    HDD_STATFS_MODE: Choice = "hdd_statfs_mode", Some("hdd_statfs"), Kind::Choice { default: 2, values: &[(0, "options.off"), (1, "hdd_statfs_always"), (2, "hdd_statfs_recording")] };
    INFOBAR_BUTTONS_USERTITLE: Bool = "infobar_buttons_usertitle", Some("miscsettings.infobar_buttons_usertitle"), Kind::Bool { default: false };
    INFOBAR_CASYSTEM_DISPLAY: Choice = "infobar_casystem_display", Some("miscsettings.infobar_casystem_display"), Kind::Choice { default: 3, values: &[(0, "options.on"), (1, "miscsettings.infobar_casystem_mode"), (2, "miscsettings.infobar_casystem_mini"), (3, "options.off")] };
    INFOBAR_CASYSTEM_DOTMATRIX: Bool = "infobar_casystem_dotmatrix", Some("miscsettings.infobar_casystem_dotmatrix"), Kind::Bool { default: false };
    INFOBAR_CASYSTEM_FRAME: Bool = "infobar_casystem_frame", Some("miscsettings.infobar_casystem_frame"), Kind::Bool { default: true };
    INFOBAR_PROGRESSBAR: Choice = "infobar_progressbar", Some("miscsettings.progressbar_infobar_position"), Kind::Choice { default: 1, values: &[(0, "miscsettings.progressbar_infobar_position_0"), (1, "miscsettings.progressbar_infobar_position_1"), (2, "miscsettings.progressbar_infobar_position_2"), (3, "miscsettings.progressbar_infobar_position_3")] };
    INFOBAR_SAT_DISPLAY: Bool = "infobar_sat_display", Some("miscsettings.infobar_sat_display"), Kind::Bool { default: true };
    INFOBAR_SHOW: Bool = "infobar_show", Some("miscsettings.infobar_show"), Kind::Bool { default: false };
    INFOBAR_SHOW_CHANNELLOGO: Choice = "infobar_show_channellogo", Some("miscsettings.infobar_disp"), Kind::Choice { default: 3, values: &[(0, "miscsettings.infobar_disp_0"), (1, "miscsettings.infobar_disp_1"), (2, "miscsettings.infobar_disp_2"), (3, "miscsettings.infobar_disp_3"), (4, "miscsettings.infobar_disp_4"), (5, "miscsettings.infobar_disp_5"), (6, "miscsettings.infobar_disp_6"), (7, "miscsettings.infobar_disp_7")] };
    INFOBAR_SHOW_DD_AVAILABLE: Bool = "infobar_show_dd_available", Some("miscsettings.infobar_show_dd_available"), Kind::Bool { default: true };
    INFOBAR_SHOW_RES: Choice = "infobar_show_res", Some("miscsettings.infobar_show_res"), Kind::Choice { default: 0, values: &[(0, "options.on"), (1, "miscsettings.infobar_show_res_simple"), (2, "options.off")] };
    INFOBAR_SHOW_SYSFS_HDD: Bool = "infobar_show_sysfs_hdd", Some("miscsettings.infobar_show_sysfs_hdd"), Kind::Bool { default: true };
    INFOBAR_SHOW_TUNER: Bool = "infobar_show_tuner", Some("miscsettings.infobar_show_tuner"), Kind::Bool { default: true };

    // timersettings.separator
    TIMER_FOLLOWSCREENINGS: Choice = "timer_followscreenings", Some("timersettings.followscreenings"), Kind::Choice { default: 1, values: &[(0, "options.off"), (1, "options.on"), (2, "options.always")] };
    ZAPTO_PRE_TIME: Int = "zapto_pre_time", Some("miscsettings.zapto_pre_time"), Kind::Int { default: 0, min: 0, max: 10 };
    RECORDING_ZAP_ON_ANNOUNCE: Bool = "recording_zap_on_announce", Some("recordingmenu.zap_on_announce"), Kind::Bool { default: false };

    // mainsettings.osd
    RADIOTEXT_ENABLE: Bool = "radiotext_enable", Some("miscsettings.radiotext"), Kind::Bool { default: true };
    WIDGET_FADE: Bool = "widget_fade", Some("colormenu.fade"), Kind::Bool { default: false };
    INFOBAR_SUBCHAN_DISP_POS: Choice = "infobar_subchan_disp_pos", Some("infoviewer.subchan_disp_pos"), Kind::Choice { default: 4, values: &[(0, "settings.pos_top_right"), (1, "settings.pos_top_left"), (2, "settings.pos_bottom_left"), (3, "settings.pos_bottom_right"), (4, "infoviewer.subchan_infobar")] };
    SCRAMBLED_MESSAGE: Bool = "scrambled_message", Some("extra.scrambled_message"), Kind::Bool { default: true };
    WINDOW_WIDTH: Int = "window_width", Some("window.width"), Kind::Int { default: 100, min: 50, max: 100 };
    WINDOW_HEIGHT: Int = "window_height", Some("window.height"), Kind::Int { default: 100, min: 50, max: 100 };

    /// What is left free at the sides of a picture of 1280x720.
    MARGIN_LEFT: Int = "margin_left", Some("margin.left"), Kind::Int { default: 0, min: 0, max: 200 };
    MARGIN_TOP: Int = "margin_top", Some("margin.top"), Kind::Int { default: 0, min: 0, max: 200 };
    MARGIN_RIGHT: Int = "margin_right", Some("margin.right"), Kind::Int { default: 0, min: 0, max: 200 };
    MARGIN_BOTTOM: Int = "margin_bottom", Some("margin.bottom"), Kind::Int { default: 0, min: 0, max: 200 };

    // miscsettings.general
    CACHE_TXT: Bool = "cacheTXT", Some("extra.cache_txt"), Kind::Bool { default: true };
    POWER_STANDBY: Bool = "power_standby", Some("extra.start_tostandby"), Kind::Bool { default: false };
    PLUGIN_HDD_DIR: Text = "plugin_hdd_dir", Some("plugins.hdd_dir"), Kind::Text { default: "/media/record/plugins" };
    PLUGINS_DISABLED: Text = "plugins_disabled", None, Kind::Text { default: "" };
    PLUGINS_GAME: Text = "plugins_game", None, Kind::Text { default: "" };
    PLUGINS_TOOL: Text = "plugins_tool", None, Kind::Text { default: "" };
    PLUGINS_SCRIPT: Text = "plugins_script", None, Kind::Text { default: "" };
    PLUGINS_LUA: Text = "plugins_lua", None, Kind::Text { default: "" };
    MOVIEPLAYER_PLUGIN: Text = "movieplayer_plugin", Some("mpkey.plugin"), Kind::Text { default: "---" };

    // miscsettings.energy
    SHUTDOWN_COUNT: Int = "shutdown_count", Some("miscsettings.shutdown_count"), Kind::Int { default: 0, min: 0, max: 999 };
    SHUTDOWN_MIN: Int = "shutdown_min", Some("miscsettings.sleeptimer"), Kind::Int { default: 180, min: 0, max: 999 };
    /// Stored the other way round: false lets the box go to standby.
    SHUTDOWN_REAL: Bool = "shutdown_real", Some("miscsettings.shutdown_real"), Kind::Bool { default: false };
    SHUTDOWN_REAL_RCDELAY: Bool = "shutdown_real_rcdelay", Some("miscsettings.shutdown_real_rcdelay"), Kind::Bool { default: false };
    SHUTDOWN_BLOCK_WHILE_RECORDING: Bool = "shutdown_block_while_recording", Some("miscsettings.shutdown_block_recording"), Kind::Bool { default: false };
    SLEEPTIMER_MIN: Choice = "sleeptimer_min", Some("miscsettings.sleeptimer_min"), Kind::Choice { default: 0, values: &[(0, "EPG"), (30, "30 min"), (60, "60 min"), (90, "90 min"), (120, "120 min"), (150, "150 min")] };

    // screensaver.menu
    SCREENSAVER_DELAY: Int = "screensaver_delay", Some("screensaver.delay"), Kind::Int { default: 10, min: 0, max: 999 };
    SCREENSAVER_DIR: Text = "screensaver_dir", Some("screensaver.dir"), Kind::Text { default: "/usr/share/tuxbox/neutrino/icons/screensaver" };
    SCREENSAVER_MODE: Choice = "screensaver_mode", Some("screensaver.mode"), Kind::Choice { default: 1, values: &[(0, "screensaver.mode_image"), (1, "screensaver.mode_clock"), (2, "screensaver.mode_clock_color")] };
    SCREENSAVER_MODE_TEXT: Bool = "screensaver_mode_text", Some("screensaver.enable_text_info"), Kind::Bool { default: false };
    SCREENSAVER_RANDOM: Bool = "screensaver_random", Some("screensaver.random"), Kind::Bool { default: false };
    SCREENSAVER_TIMEOUT: Int = "screensaver_timeout", Some("screensaver.timeout"), Kind::Int { default: 10, min: 0, max: 60 };

    // audiomenu.pref_languages
    AUTO_LANG: Bool = "auto_lang", Some("audiomenu.auto_lang"), Kind::Bool { default: true };
    AUDIO_DESCRIPTION: Bool = "audio_description", Some("audiomenu.audio_description"), Kind::Bool { default: false };
    AUTO_SUBS: Bool = "auto_subs", Some("audiomenu.auto_subs"), Kind::Bool { default: false };

    // subtitles.head
    SUBS_CHARSET: Text = "subs_charset", Some("subtitles.charset"), Kind::Text { default: "CP1252" };

    // mainsettings.language
    LANGUAGE: Text = "language", Some("languagesetup.osd"), Kind::Text { default: "" };
    TIMEZONE: Text = "timezone", Some("mainsettings.timezone"), Kind::Text { default: "(GMT+01:00) Amsterdam, Berlin, Bern, Rome, Vienna" };

    // miscsettings.epg_head
    EPG_DIR: Text = "epg_dir", Some("miscsettings.epg_dir"), Kind::Text { default: "/media/record/epg" };
    EPG_CACHE_TIME: Int = "epg_cache_time", Some("miscsettings.epg_cache"), Kind::Int { default: 7, min: 0, max: 99 };
    EPG_EXTENDEDCACHE_TIME: Int = "epg_extendedcache_time", Some("miscsettings.epg_extendedcache"), Kind::Int { default: 168, min: 0, max: 999 };
    EPG_MAX_EVENTS: Int = "epg_max_events", Some("miscsettings.epg_max_events"), Kind::Int { default: 60000, min: 0, max: 999999 };
    EPG_OLD_EVENTS: Int = "epg_old_events", Some("miscsettings.epg_old_events"), Kind::Int { default: 168, min: 0, max: 999 };
    EPG_READ: Bool = "epg_read", Some("miscsettings.epg_read"), Kind::Bool { default: true };
    EPG_READ_FREQUENTLY: Bool = "epg_read_frequently", Some("miscsettings.epg_read_frequently"), Kind::Bool { default: true };
    EPG_SAVE: Bool = "epg_save", Some("miscsettings.epg_save"), Kind::Bool { default: false };
    EPG_SAVE_FREQUENTLY: Bool = "epg_save_frequently", Some("miscsettings.epg_save_frequently"), Kind::Bool { default: false };
    EPG_SAVE_MODE: Bool = "epg_save_mode", Some("miscsettings.epg_save_mode"), Kind::Bool { default: false };
    EPG_SAVE_STANDBY: Bool = "epg_save_standby", Some("miscsettings.epg_save_standby"), Kind::Bool { default: true };
    EPG_SCAN: Choice = "epg_scan", Some("miscsettings.epg_scan_bouquets"), Kind::Choice { default: 2, values: &[(1, "miscsettings.epg_scan_bq"), (2, "miscsettings.epg_scan_fav"), (3, "miscsettings.epg_scan_sel")] };
    EPG_SCAN_MODE: Choice = "epg_scan_mode", Some("miscsettings.epg_scan"), Kind::Choice { default: 3, values: &[(0, "options.off"), (2, "miscsettings.epg_scan_standby"), (1, "miscsettings.epg_scan_live"), (3, "miscsettings.epg_scan_always")] };

    // eventfinder.head
    EPG_SEARCH_HISTORY_MAX: Int = "epg_search_history_max", Some("eventfinder.max_history"), Kind::Int { default: 10, min: 0, max: 50 };

    // mainsettings.network
    IFNAME: Text = "ifname", Some("networkmenu.select_if"), Kind::Text { default: "" };

    // audioplayer.internetradio.name
    NETWORK_NFS_AUDIOPLAYERDIR: Text = "network_nfs_audioplayerdir", Some("audioplayer.defdir"), Kind::Text { default: "/media/record/music" };
    NETWORK_NFS_STREAMRIPPERDIR: Text = "network_nfs_streamripperdir", Some("audioplayer.streamripper_dir"), Kind::Text { default: "/media/record/music/streamripper" };
    AUDIOPLAYER_COVER_AS_SCREENSAVER: Bool = "audioplayer_cover_as_screensaver", Some("audioplayer.cover_as_screensaver"), Kind::Bool { default: true };
    AUDIOPLAYER_DISPLAY: Choice = "audioplayer_display", Some("audioplayer.display_order"), Kind::Choice { default: 0, values: &[(0, "audioplayer.artist_title"), (1, "audioplayer.title_artist")] };
    AUDIOPLAYER_ENABLE_SC_METADATA: Bool = "audioplayer_enable_sc_metadata", Some("audioplayer.enable_sc_metadata"), Kind::Bool { default: true };
    AUDIOPLAYER_FOLLOW: Bool = "audioplayer_follow", Some("audioplayer.follow"), Kind::Bool { default: false };
    AUDIOPLAYER_HIGHPRIO: Bool = "audioplayer_highprio", Some("audioplayer.highprio"), Kind::Bool { default: false };
    AUDIOPLAYER_REPEAT_ON: Bool = "audioplayer_repeat_on", Some("audioplayer.repeat_on"), Kind::Bool { default: false };
    AUDIOPLAYER_SELECT_TITLE_BY_NAME: Bool = "audioplayer_select_title_by_name", Some("audioplayer.select_title_by_name"), Kind::Bool { default: false };
    AUDIOPLAYER_SHOW_PLAYLIST: Bool = "audioplayer_show_playlist", Some("audioplayer.show_playlist"), Kind::Bool { default: true };
    AUDIOPLAYER_TURNTABLE: Bool = "audioplayer_turntable", Some("audioplayer.turntable"), Kind::Bool { default: true };
    RADIO_GLOW: Bool = "radio_glow", Some("audioplayer.radio_glow"), Kind::Bool { default: true };
    INETRADIO_AUTOSTART: Bool = "inetradio_autostart", Some("inetradio.autostart"), Kind::Bool { default: false };

    // moviebrowser.directories
    NETWORK_NFS_MOVIEDIR: Text = "network_nfs_moviedir", Some("moviebrowser.dir"), Kind::Text { default: "/media/record/movies" };

    // pictureviewer.head
    NETWORK_NFS_PICTUREDIR: Text = "network_nfs_picturedir", Some("pictureviewer.defdir"), Kind::Text { default: "/media/record/pictures" };
    PICVIEWER_SCALING: Choice = "picviewer_scaling", Some("pictureviewer.scaling"), Kind::Choice { default: 1, values: &[(1, "pictureviewer.resize.simple"), (2, "pictureviewer.resize.color_average"), (0, "pictureviewer.resize.none")] };
    PICVIEWER_SLIDE_TIME: Int = "picviewer_slide_time", Some("pictureviewer.slide_time"), Kind::Int { default: 10, min: 0, max: 999 };

    // mainsettings.recording
    NETWORK_NFS_RECORDINGDIR: Text = "network_nfs_recordingdir", Some("recordingmenu.defdir"), Kind::Text { default: "/media/record/movies" };
    RECORD_HOURS: Int = "record_hours", Some("extra.record_time"), Kind::Int { default: 4, min: 1, max: 24 };
    RECORDING_ALREADY_FOUND_CHECK: Bool = "recording_already_found_check", Some("recordingmenu.already_found_check"), Kind::Bool { default: false };
    RECORDING_BUFSIZE: Int = "recording_bufsize", Some("extra.record_bufsize"), Kind::Int { default: 4, min: 1, max: 25 };
    RECORDING_BUFSIZE_DMX: Int = "recording_bufsize_dmx", Some("extra.record_bufsize_dmx"), Kind::Int { default: 2, min: 1, max: 25 };
    RECORDING_EPG_FOR_END: Choice = "recording_epg_for_end", Some("recordingmenu.end_of_recording_name"), Kind::Choice { default: 1, values: &[(0, "recordingmenu.end_of_recording_max"), (1, "recordingmenu.end_of_recording_epg")] };
    RECORDINGMENU_FILENAME_TEMPLATE: Text = "recordingmenu.filename_template", Some("recordingmenu.filename_template"), Kind::Text { default: "%C_%T_%d_%t" };
    RECORDING_SAVE_IN_CHANNELDIR: Bool = "recording_save_in_channeldir", Some("recordingmenu.save_in_channeldir"), Kind::Bool { default: false };
    RECORDING_SLOW_WARNING: Bool = "recording_slow_warning", Some("recordingmenu.slow_warn"), Kind::Bool { default: true };
    RECORDING_STARTSTOP_MSG: Bool = "recording_startstop_msg", Some("recording.startstop_msg"), Kind::Bool { default: true };
    RECORDING_MARK_ADS: Bool = "recording_mark_ads", Some("recording.mark_ads"), Kind::Bool { default: true };
    RECORDING_LIBRARY: Bool = "recording_library", Some("recording.library"), Kind::Bool { default: true };
    AUTO_COVER: Bool = "auto_cover", Some("recordingmenu.auto_cover"), Kind::Bool { default: true };

    // miscsettings.channellogos
    LOGO_HDD_DIR: Text = "logo_hdd_dir", Some("miscsettings.infobar_logo_hdd_dir"), Kind::Text { default: "/media/record/logos" };
    CHANNELLIST_SHOW_CHANNELLOGO: Choice = "channellist_show_channellogo", Some("channellist.show_channellogo"), Kind::Choice { default: 1, values: &[(0, "options.off"), (1, "settings.pos_right"), (2, "settings.pos_left"), (4, "settings.pos_center")] };
    CHANNELLIST_SHOW_EVENTLOGO: Bool = "channellist_show_eventlogo", Some("channellist.show_eventlogo"), Kind::Bool { default: true };

    // recordingmenu.apids
    RECORDINGMENU_STREAM_SUBTITLE_PIDS: Bool = "recordingmenu.stream_subtitle_pids", Some("recordingmenu.dvbsub_pids"), Kind::Bool { default: true };
    RECORDINGMENU_STREAM_VTXT_PID: Bool = "recordingmenu.stream_vtxt_pid", Some("recordingmenu.vtxt_pid"), Kind::Bool { default: true };
    RECORDING_AUDIO_PIDS_DEFAULT: Int = "recording_audio_pids_default", Some("recordingmenu.apids"), Kind::Int { default: 5, min: 0, max: 7 };

    // miscsettings.streaming
    STREAMING_PORT: Int = "streaming_port", Some("streaming.port"), Kind::Int { default: 31339, min: 0, max: 99999 };

    // recordingmenu.timeshift
    TIMESHIFTDIR: Text = "timeshiftdir", Some("recordingmenu.tsdir"), Kind::Text { default: "" };
    TIMESHIFT_AUTO: Int = "timeshift_auto", Some("extra.timeshift_auto"), Kind::Int { default: 0, min: 0, max: 300 };
    TIMESHIFT_HOURS: Int = "timeshift_hours", Some("extra.record_time_ts"), Kind::Int { default: 4, min: 1, max: 24 };
    TIMESHIFT_PAUSE: Bool = "timeshift_pause", Some("extra.timeshift_pause"), Kind::Bool { default: true };

    // networkmenu.ntptitle
    NETWORK_NTPENABLE: Choice = "network_ntpenable", Some("networkmenu.ntpenable"), Kind::Choice { default: 1, values: &[(0, "options.ntp_off"), (1, "options.ntp_on")] };
    NETWORK_NTPSERVER: Text = "network_ntpserver", Some("networkmenu.ntpserver"), Kind::Text { default: "0.de.pool.ntp.org" };
    NETWORK_NTPREFRESH: Text = "network_ntprefresh", Some("networkmenu.ntprefresh"), Kind::Text { default: "30" };

    // webtv.head
    WEBTV_XML_AUTO: Bool = "webtv_xml_auto", Some("webtv.xml.auto"), Kind::Bool { default: true };
    WEBTV_BOX_TUNERS: Bool = "webtv_box_tuners", Some("webtv.box_tuners"), Kind::Bool { default: true };
    WEBTV_STREAM_RESTART_ATTEMPTS: Int = "webtv_stream_restart_attempts", Some("webtv.stream_restart_attempts"), Kind::Int { default: 1, min: 0, max: 3 };
    WEBTV_DNS_DIAGNOSTICS: Bool = "webtv_dns_diagnostics", Some("webtv.dns.diagnostics"), Kind::Bool { default: true };

    // webradio.head
    WEBRADIO_XML_AUTO: Bool = "webradio_xml_auto", Some("webradio.xml.auto"), Kind::Bool { default: true };

    // livestream.head
    LIVESTREAM_RESOLUTION: Choice = "livestreamResolution", Some("livestream.resolution"), Kind::Choice { default: 1920, values: &[(3840, "3840x2160"), (2560, "2560x1440"), (1920, "1920x1080"), (1280, "1280x720"), (854, "854x480"), (640, "640x360"), (480, "480x270")] };

    // screenshot.menu
    SCREENSHOT_DIR: Text = "screenshot_dir", Some("screenshot.defdir"), Kind::Text { default: "/media/record/movies" };
    SCREENSHOT_COUNT: Int = "screenshot_count", Some("screenshot.count"), Kind::Int { default: 1, min: 1, max: 5 };
    SCREENSHOT_COVER: Bool = "screenshot_cover", Some("screenshot.cover"), Kind::Bool { default: false };
    SCREENSHOT_FORMAT: Choice = "screenshot_format", Some("screenshot.format"), Kind::Choice { default: 1, values: &[(0, "PNG"), (1, "JPEG"), (2, "BMP")] };
    SCREENSHOT_MODE: Choice = "screenshot_mode", Some("screenshot.res"), Kind::Choice { default: 0, values: &[(0, "screenshot.tv"), (1, "screenshot.osd")] };
    SCREENSHOT_SCALE: Bool = "screenshot_scale", Some("screenshot.scale"), Kind::Bool { default: false };
    SCREENSHOT_VIDEO: Bool = "screenshot_video", Some("screenshot.video"), Kind::Bool { default: true };

    // flashupdate.settings
    SOFTUPDATE_AUTOCHECK: Bool = "softupdate_autocheck", Some("flashupdate.autocheck"), Kind::Bool { default: false };
    SOFTUPDATE_PROXYSERVER: Text = "softupdate_proxyserver", Some("flashupdate.proxyserver"), Kind::Text { default: "" };
    SOFTUPDATE_PROXYUSERNAME: Text = "softupdate_proxyusername", Some("flashupdate.proxyusername"), Kind::Text { default: "" };
    SOFTUPDATE_URL_FILE: Text = "softupdate_url_file", Some("flashupdate.url_file"), Kind::Text { default: "/var/etc/update.urls" };
    UPDATE_DIR: Text = "update_dir", Some("extra.update_dir"), Kind::Text { default: "/media/record" };

    // miscsettings.onlineservices
    ASSISTANT_ENABLED: Bool = "assistant_enabled", Some("assistant.enabled"), Kind::Bool { default: false };
    YOUTUBE_ENABLED: Bool = "youtube_enabled", Some("youtube.enabled"), Kind::Bool { default: true };
    TMDB_ENABLED: Bool = "tmdb_enabled", Some("tmdb.enabled"), Kind::Bool { default: true };
    OMDB_ENABLED: Bool = "omdb_enabled", Some("omdb.enabled"), Kind::Bool { default: true };
    SHOUTCAST_ENABLED: Bool = "shoutcast_enabled", Some("shoutcast.enabled"), Kind::Bool { default: true };

    // assistant.head
    ASSISTANT_BACKEND: Choice = "assistant_backend", Some("assistant_setup.backend"), Kind::Choice { default: 0, values: &[(0, "assistant_setup.backend_claude"), (1, "assistant_setup.backend_openai")] };
    ASSISTANT_CLAUDE_MODEL: Text = "assistant_claude_model", Some("assistant_setup.model"), Kind::Text { default: "claude-opus-5-6" };
    ASSISTANT_CLAUDE_EFFORT: Choice = "assistant_claude_effort", Some("assistant_setup.effort"), Kind::Choice { default: 1, values: &[(0, "assistant_setup.effort_default"), (1, "assistant_setup.effort_low"), (2, "assistant_setup.effort_medium"), (3, "assistant_setup.effort_high")] };
    ASSISTANT_OPENAI_URL: Text = "assistant_openai_url", Some("assistant_setup.url"), Kind::Text { default: "" };
    ASSISTANT_OPENAI_MODEL: Text = "assistant_openai_model", Some("assistant_setup.model"), Kind::Text { default: "" };
    ASSISTANT_STT_URL: Text = "assistant_stt_url", Some("assistant_setup.url"), Kind::Text { default: "" };
    ASSISTANT_STT_MODEL: Text = "assistant_stt_model", Some("assistant_setup.model"), Kind::Text { default: "whisper-1" };
    ASSISTANT_STT_LANGUAGE: Text = "assistant_stt_language", Some("assistant_setup.stt_language"), Kind::Text { default: "" };
    ASSISTANT_STT_DEVICE: Text = "assistant_stt_device", Some("assistant_setup.stt_device"), Kind::Text { default: "default" };
    ASSISTANT_BOX_SERVER: Bool = "assistant_box_server", Some("assistant_setup.box_server_enabled"), Kind::Bool { default: false };
    ASSISTANT_BOX_SERVER_URL: Text = "assistant_box_server_url", Some("assistant_setup.public_url"), Kind::Text { default: "" };

    // fontmenu.head
    FONT_FILE: Text = "font_file", Some("colormenu.font"), Kind::Text { default: "/usr/share/tuxbox/fonts/neutrino.ttf" };
    FONT_FILE_MONOSPACE: Text = "font_file_monospace", Some("colormenu.font_ttx"), Kind::Text { default: "/usr/share/tuxbox/fonts/tuxtxt.ttf" };

    // fontmenu.scaling
    FONT_SCALING_X: Int = "font_scaling_x", Some("fontmenu.scaling_x"), Kind::Int { default: 100, min: 50, max: 200 };
    FONT_SCALING_Y: Int = "font_scaling_y", Some("fontmenu.scaling_y"), Kind::Int { default: 100, min: 50, max: 200 };

    // weather.enabled
    WEATHER_ENABLED: Bool = "weather_enabled", Some("weather.enabled"), Kind::Bool { default: true };
    WEATHER_CITY: Text = "weather_city", Some("weather.location"), Kind::Text { default: "Berlin" };
    WEATHER_LOCATION: Text = "weather_location", Some("weather.location"), Kind::Text { default: "52.52,13.40" };

    // adzap
    ADZAP_ZAP_ON_ACTIVATION: Choice = "adzap_zapOnActivation", Some("adzap.zap"), Kind::Choice { default: 0, values: &[(0, "adzap.zap_off"), (1, "adzap.zap_to_last_channel"), (2, "adzap.zap_to_start_channel")] };
    ADZAP_WRITE_DATA: Bool = "adzap_writeData", Some("adzap.writedata"), Kind::Bool { default: false };

    // mainsettings.multimedia
    MOVIEPLAYER_DISPLAY_PLAYTIME: Bool = "movieplayer_display_playtime", Some("movieplayer.display_playtime"), Kind::Bool { default: false };
    RENDERER: Bool = "renderer", Some("cast.setting"), Kind::Bool { default: true };
    MOVIEPLAYER_STILLS: Bool = "movieplayer_stills", Some("films.stills"), Kind::Bool { default: true };
    MOVIEPLAYER_EOF_CNT: Int = "movieplayer_eof_cnt", Some("movieplayer.eof_cnt"), Kind::Int { default: 1, min: 1, max: 10 };

    // widevine.head
    WIDEVINE: Bool = "widevine", Some("widevine.enabled"), Kind::Bool { default: false };

    // filebrowser.head
    FILEBROWSER_DENYDIRECTORYLEAVE: Bool = "filebrowser_denydirectoryleave", Some("filebrowser.denydirectoryleave"), Kind::Bool { default: false };
    FILEBROWSER_SHOWRIGHTS: Bool = "filebrowser_showrights", Some("filebrowser.showrights"), Kind::Bool { default: true };

    // miscsettings.infoclock
    MODE_CLOCK: Bool = "mode_clock", Some("miscsettings.infoclock"), Kind::Bool { default: false };
    INFO_CLOCK_BACKGROUND: Bool = "infoClockBackground", Some("clock_background"), Kind::Bool { default: false };
    INFO_CLOCK_FONT_SIZE: Int = "infoClockFontSize", Some("clock_size_height"), Kind::Int { default: 30, min: 30, max: 120 };
    INFO_CLOCK_SECONDS: Bool = "infoClockSeconds", Some("clock_seconds"), Kind::Bool { default: false };

    // miscsettings.volume
    SHOW_MUTE_ICON: Bool = "show_mute_icon", Some("extra.show_mute_icon"), Kind::Bool { default: false };
    VOLUME_DIGITS: Bool = "volume_digits", Some("extra.volume_digits"), Kind::Bool { default: true };
    VOLUME_POS: Choice = "volume_pos", Some("extra.volume_pos"), Kind::Choice { default: 5, values: &[(0, "settings.pos_top_right"), (1, "settings.pos_top_left"), (2, "settings.pos_bottom_left"), (3, "settings.pos_bottom_right"), (4, "settings.pos_top_center"), (5, "settings.pos_bottom_center"), (6, "settings.pos_higher_center")] };
    VOLUME_SIZE: Int = "volume_size", Some("extra.volume_size"), Kind::Int { default: 26, min: 1, max: 50 };

    // settings.menus
    MENU_POS: Choice = "menu_pos", Some("settings.menu_pos"), Kind::Choice { default: 0, values: &[(0, "settings.pos_center"), (1, "settings.pos_top_left"), (2, "settings.pos_top_right"), (3, "settings.pos_bottom_left"), (4, "settings.pos_bottom_right")] };
    SHOW_MENU_HINTS: Bool = "show_menu_hints", Some("settings.menu_hints"), Kind::Bool { default: true };
    MENU_NUMBERS: Bool = "menu_numbers", Some("settings.menu_numbers"), Kind::Bool { default: true };
    SPEECH_ENABLED: Bool = "speech_enabled", Some("settings.speech"), Kind::Bool { default: false };
    SPEECH_RATE: Int = "speech_rate", Some("settings.speech_rate"), Kind::Int { default: 2, min: 1, max: 10 };

    // eventlist.name
    BIG_FONTS: Bool = "bigFonts", None, Kind::Bool { default: true };
    EVENTLIST_ADDITIONAL: Bool = "eventlist_additional", Some("eventlist.additional"), Kind::Bool { default: true };
    EVENTLIST_EPGPLUS: Bool = "eventlist_epgplus", Some("eventlist.epgplus"), Kind::Bool { default: true };

    // keybindingmenu.channellist
    BOUQUETLIST_MODE: Choice = "bouquetlist_mode", Some("keybindingmenu.bouquetlist_mode"), Kind::Choice { default: 0, values: &[(0, "keybindingmenu.channellist"), (1, "keybindingmenu.favorites")] };
    SMS_CHANNEL: Bool = "sms_channel", Some("extra.sms_channel"), Kind::Bool { default: false };

    // keybindingmenu.edit
    HBBTV_RED_KEY: Bool = "hbbtv_red_key", Some("keybindingmenu.hbbtv_red"), Kind::Bool { default: true };
    MENU_LEFT_EXIT: Bool = "menu_left_exit", Some("extra.menu_left_exit"), Kind::Bool { default: false };
    KEY_HOLD_DURATION: Int = "key_hold_duration", Some("keybindingmenu.longkeypress_duration"), Kind::Int { default: 0, min: 0, max: 9999 };
    REPEAT_BLOCKER: Int = "repeat_blocker", Some("keybindingmenu.repeatblock"), Kind::Int { default: 450, min: 0, max: 999 };
    REPEAT_GENERICBLOCKER: Int = "repeat_genericblocker", Some("keybindingmenu.repeatblockgeneric"), Kind::Int { default: 100, min: 0, max: 999 };
    MODE_LEFT_RIGHT_KEY_TV: Choice = "mode_left_right_key_tv", Some("keybindingmenu.mode_left_right_key_tv"), Kind::Choice { default: 1, values: &[(0, "keybindingmenu.mode_left_right_key_tv_zap"), (1, "keybindingmenu.mode_left_right_key_tv_vzap"), (2, "keybindingmenu.mode_left_right_key_tv_volume"), (3, "keybindingmenu.mode_left_right_key_tv_infobar")] };

    // moviebrowser.head
    SMS_MOVIE: Bool = "sms_movie", Some("extra.sms_movie"), Kind::Bool { default: true };

    // personalize.head
    PERSONALIZE_PINSTATUS: Bool = "personalize_pinstatus", Some("personalize.pin_in_use"), Kind::Bool { default: false };

    // usermenus.head
    PERSONALIZE_USERMENU_SHOW_CANCEL: Bool = "personalize_usermenu_show_cancel", Some("personalize.usermenu_show_cancel"), Kind::Bool { default: true };

    // colormenu.timing
    TIMING_MENU: Int = "timing.menu", Some("timing.menu"), Kind::Int { default: 240, min: 0, max: 240 };
    TIMING_CHANLIST: Int = "timing.chanlist", Some("timing.chanlist"), Kind::Int { default: 60, min: 0, max: 240 };
    TIMING_EPG: Int = "timing.epg", Some("timing.epg"), Kind::Int { default: 240, min: 0, max: 240 };
    TIMING_VOLUMEBAR: Int = "timing.volumebar", Some("timing.volumebar"), Kind::Int { default: 3, min: 0, max: 240 };
    TIMING_FILEBROWSER: Int = "timing.filebrowser", Some("timing.filebrowser"), Kind::Int { default: 60, min: 0, max: 240 };
    TIMING_NUMERICZAP: Int = "timing.numericzap", Some("timing.numericzap"), Kind::Int { default: 3, min: 0, max: 240 };
    TIMING_POPUP_MESSAGES: Int = "timing.popup_messages", Some("timing.popup_messages"), Kind::Int { default: 6, min: 0, max: 240 };
    TIMING_STATIC_MESSAGES: Int = "timing.static_messages", Some("timing.static_messages"), Kind::Int { default: 60, min: 0, max: 240 };
    TIMING_INFOBAR_TV: Int = "timing.infobar_tv", Some("timing.infobar_tv"), Kind::Int { default: 6, min: -1, max: 240 };
    TIMING_INFOBAR_RADIO: Int = "timing.infobar_radio", Some("timing.infobar_radio"), Kind::Int { default: -1, min: -1, max: 240 };
    TIMING_INFOBAR_MEDIA_AUDIO: Int = "timing.infobar_media_audio", Some("timing.infobar_media_audio"), Kind::Int { default: -1, min: -1, max: 240 };
    TIMING_INFOBAR_MEDIA_VIDEO: Int = "timing.infobar_media_video", Some("timing.infobar_media_video"), Kind::Int { default: 6, min: -1, max: 240 };

    // Font sizes
    FONTSIZE_MENU: Int = "fontsize.menu", Some("fontsize.menu"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_MENU_TITLE: Int = "fontsize.menu_title", Some("fontsize.menu_title"), Kind::Int { default: 30, min: 0, max: 999 };
    FONTSIZE_MENU_INFO: Int = "fontsize.menu_info", Some("fontsize.menu_info"), Kind::Int { default: 16, min: 0, max: 999 };
    FONTSIZE_MENU_FOOT: Int = "fontsize.menu_foot", Some("fontsize.menu_foot"), Kind::Int { default: 14, min: 0, max: 999 };
    FONTSIZE_EPG_TITLE: Int = "fontsize.epg_title", Some("fontsize.epg_title"), Kind::Int { default: 25, min: 0, max: 999 };
    FONTSIZE_EPG_INFO1: Int = "fontsize.epg_info1", Some("fontsize.epg_info1"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_EPG_INFO2: Int = "fontsize.epg_info2", Some("fontsize.epg_info2"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_EPG_DATE: Int = "fontsize.epg_date", Some("fontsize.epg_date"), Kind::Int { default: 15, min: 0, max: 999 };
    FONTSIZE_EPGPLUS_ITEM: Int = "fontsize.epgplus_item", Some("fontsize.epgplus_item"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_EVENTLIST_TITLE: Int = "fontsize.eventlist_title", Some("fontsize.eventlist_title"), Kind::Int { default: 30, min: 0, max: 999 };
    FONTSIZE_EVENTLIST_ITEMLARGE: Int = "fontsize.eventlist_itemlarge", Some("fontsize.eventlist_itemlarge"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_EVENTLIST_ITEMSMALL: Int = "fontsize.eventlist_itemsmall", Some("fontsize.eventlist_itemsmall"), Kind::Int { default: 14, min: 0, max: 999 };
    FONTSIZE_EVENTLIST_DATETIME: Int = "fontsize.eventlist_datetime", Some("fontsize.eventlist_datetime"), Kind::Int { default: 16, min: 0, max: 999 };
    FONTSIZE_EVENTLIST_EVENT: Int = "fontsize.eventlist_event", Some("fontsize.eventlist_event"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_CHANNELLIST: Int = "fontsize.channellist", Some("fontsize.channellist"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_CHANNELLIST_DESCR: Int = "fontsize.channellist_descr", Some("fontsize.channellist_descr"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_CHANNELLIST_NUMBER: Int = "fontsize.channellist_number", Some("fontsize.channellist_number"), Kind::Int { default: 14, min: 0, max: 999 };
    FONTSIZE_CHANNELLIST_EVENT: Int = "fontsize.channellist_event", Some("fontsize.channellist_event"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_CHANNEL_NUM_ZAP: Int = "fontsize.channel_num_zap", Some("fontsize.channel_num_zap"), Kind::Int { default: 40, min: 0, max: 999 };
    FONTSIZE_INFOBAR_NUMBER: Int = "fontsize.infobar_number", Some("fontsize.infobar_number"), Kind::Int { default: 50, min: 0, max: 999 };
    FONTSIZE_INFOBAR_CHANNAME: Int = "fontsize.infobar_channame", Some("fontsize.infobar_channame"), Kind::Int { default: 30, min: 0, max: 999 };
    FONTSIZE_INFOBAR_INFO: Int = "fontsize.infobar_info", Some("fontsize.infobar_info"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_INFOBAR_SMALL: Int = "fontsize.infobar_small", Some("fontsize.infobar_small"), Kind::Int { default: 14, min: 0, max: 999 };
    FONTSIZE_FILEBROWSER_ITEM: Int = "fontsize.filebrowser_item", Some("fontsize.filebrowser_item"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_MENU_HINT: Int = "fontsize.menu_hint", Some("fontsize.menu_hint"), Kind::Int { default: 16, min: 0, max: 999 };
    FONTSIZE_MOVIEBROWSER_HEAD: Int = "fontsize.moviebrowser_head", Some("fontsize.moviebrowser_head"), Kind::Int { default: 15, min: 0, max: 999 };
    FONTSIZE_MOVIEBROWSER_LIST: Int = "fontsize.moviebrowser_list", Some("fontsize.moviebrowser_list"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_MOVIEBROWSER_INFO: Int = "fontsize.moviebrowser_info", Some("fontsize.moviebrowser_info"), Kind::Int { default: 17, min: 0, max: 999 };
    FONTSIZE_SUBTITLES: Int = "fontsize.subtitles", Some("fontsize.subtitles"), Kind::Int { default: 25, min: 0, max: 999 };
    FONTSIZE_MESSAGE_TEXT: Int = "fontsize.message_text", Some("fontsize.message_text"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_BUTTON_TEXT: Int = "fontsize.button_text", Some("fontsize.button_text"), Kind::Int { default: 14, min: 0, max: 999 };
    FONTSIZE_GENERAL_WINDOW_TEXT: Int = "fontsize.general_window_text", Some("fontsize.general_window_text"), Kind::Int { default: 20, min: 0, max: 999 };
    FONTSIZE_WINDOW_RADIOTEXT_DESC0: Int = "fontsize.window_radiotext_desc0", Some("fontsize.window_radiotext_desc0"), Kind::Int { default: 22, min: 0, max: 999 };
    FONTSIZE_WINDOW_RADIOTEXT_DESC1: Int = "fontsize.window_radiotext_desc1", Some("fontsize.window_radiotext_desc1"), Kind::Int { default: 17, min: 0, max: 999 };
}
