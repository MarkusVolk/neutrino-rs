//! What is on the pages of the main menu and of the settings. Only settings that do something are here.

use super::Exit;
use super::about::Kind;
use super::assistant::AssistantOrder;
use super::manage::{ManageOrder, ThemeOrder, What};
use super::media::MediaOrder;
use super::network::NetOrder;
use super::quick::Order;
use super::setup::Form;
use super::sources::SourceOrder;
use super::volumes::VolumeOrder;
use super::web::WebOrder;
use nn_config::lists::Sources;
use nn_config::{Settings, look, table};
use nn_script::Integration;
use nn_ui::Colour;

pub(crate) use nn_config::Setting;

pub(crate) struct Page {
    pub title: &'static str,
    pub icon: &'static str,
    pub entries: &'static [Entry],
    /// The plugins that want to be there are, too.
    pub plugins: Integration,
}

/// There is one of each.
impl PartialEq for Page {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Page {}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.title)
    }
}

pub(crate) enum Entry {
    /// Text and hint.
    Order(&'static str, &'static str, Option<Colour>, Order),
    Page(&'static Page, &'static str),
    Heading(&'static str),
    Line,
    Value(Value),
    Language,
    /// The time zone of the box.
    Zone,
    /// What the display shows, tried before it is kept.
    Resolution,
    /// The channel to start with, of radio or not: text and hint.
    Start(bool, &'static str, &'static str),
    /// One of the languages the viewer understands: beginning of the key, text, place in the list.
    Dear(&'static str, &'static str, usize),
}

pub(crate) struct Value {
    pub setting: &'static Setting,
    pub hint: &'static str,
    /// Texts for special numbers.
    pub names: &'static [(i64, &'static str)],
    pub unit: &'static str,
    /// Shown as "on" while it is off.
    pub inverted: bool,
    /// Without a chance to change it, it is greyed out.
    pub active: fn(&Settings) -> bool,
    pub chosen: Chosen,
    /// From one number to the next.
    pub step: i64,
}

/// How the viewer says what a text is to be.
#[derive(Clone, Copy)]
pub(crate) enum Chosen {
    Typed,
    /// From the disks.
    Folder,
    /// With one of these endings.
    File(&'static [&'static str]),
}

const fn value(setting: &'static Setting, hint: &'static str) -> Value {
    Value { setting, hint, names: &[], unit: "", inverted: false, active: |_| true, chosen: Chosen::Typed, step: 1 }
}

const fn folder(setting: &'static Setting, hint: &'static str) -> Entry {
    Entry::Value(Value { chosen: Chosen::Folder, ..value(setting, hint) })
}

const fn time(setting: &'static Setting, hint: &'static str) -> Entry {
    const OFF: &[(i64, &str)] = &[(-1, "timing.off_auto"), (0, "timing.off")];
    Entry::Value(Value { names: OFF, unit: "unit.short.second", ..value(setting, hint) })
}

fn saves_guide(settings: &Settings) -> bool {
    settings.get(table::EPG_SAVE)
}

fn has_cec(settings: &Settings) -> bool {
    settings.get(table::HDMI_CEC_MODE) != 0
}

fn has_standby(settings: &Settings) -> bool {
    !settings.get(table::SHUTDOWN_REAL)
}

pub(crate) static MAIN: Page = Page {
    title: "mainmenu.head",
    icon: "mainmenue",
    plugins: Integration::Main,
    entries: &[
        Entry::Order("mainmenu.tvradio_switch", "menu.hint_tvradio_switch", Some(Colour::Red), Order::Radio),
        Entry::Order("moviebrowser.head", "menu.hint_movie", Some(Colour::Green), Order::Films),
        Entry::Order("timerlist.name", "menu.hint_timers", Some(Colour::Yellow), Order::Timers),
        Entry::Order("mainmenu.media", "multimedia.hint", Some(Colour::Blue), Order::Show(&MULTIMEDIA)),
        Entry::Order("mainmenu.games", "menu.hint_games", None, Order::Games),
        Entry::Order("mainmenu.lua", "menu.hint_lua", None, Order::Plugins),
        Entry::Line,
        Entry::Page(&SETTINGS, "menu.hint_settings"),
        Entry::Page(&SERVICE, "menu.hint_service"),
        Entry::Line,
        Entry::Order("quick.title", "quick.hint", None, Order::Quick),
        Entry::Order("mainmenu.poweroff_menu", "menu.hint_poweroff_menu", None, Order::Power),
    ],
};

/// The media libraries follow, which are all plugins.
pub(super) static MULTIMEDIA: Page = Page {
    title: "mainmenu.media",
    icon: "multimedia",
    plugins: Integration::Multimedia,
    entries: &[
        Entry::Order("mainmenu.audioplayer", "menu.hint_aplay", Some(Colour::Red), Order::Media(MediaOrder::Music)),
        Entry::Order("inetradio.name", "menu.hint_inetradio", Some(Colour::Green), Order::Media(MediaOrder::Radio)),
        Entry::Order(
            "movieplayer.fileplayback_video",
            "menu.hint_fileplay_video",
            Some(Colour::Yellow),
            Order::Media(MediaOrder::Files(crate::media::Kind::Film)),
        ),
        Entry::Order("mainmenu.pictureviewer", "menu.hint_picview", None, Order::Media(MediaOrder::Pictures)),
        Entry::Order("upnpbrowser.head", "menu.hint_upnp", None, Order::Media(MediaOrder::Servers)),
        Entry::Order("assistant.head", "menu.hint_assistant", None, Order::Assistant(AssistantOrder::Open)),
    ],
};

const fn if_offered(value: Value) -> Entry {
    Entry::Value(Value { active: |s| s.get(table::ASSISTANT_ENABLED), ..value })
}

/// The assistant and those of others, for which this box is a server.
pub(super) static ASSISTANT: Page = Page {
    title: "assistant.head",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::ASSISTANT_ENABLED.info(), "menu.hint_assistant_enabled")),
        if_offered(value(table::ASSISTANT_BACKEND.info(), "menu.hint_assistant_backend")),
        Entry::Heading("assistant_setup.backend_claude"),
        Entry::Order(
            "assistant_setup.key",
            "assistant.key_hint",
            None,
            Order::Password("assistant_claude_key", "assistant_setup.key"),
        ),
        if_offered(value(table::ASSISTANT_CLAUDE_MODEL.info(), "assistant.model_hint")),
        if_offered(value(table::ASSISTANT_CLAUDE_EFFORT.info(), "menu.hint_assistant_effort")),
        Entry::Heading("assistant_setup.backend_openai"),
        if_offered(value(table::ASSISTANT_OPENAI_URL.info(), "menu.hint_assistant_openai_url")),
        Entry::Order(
            "assistant_setup.key",
            "assistant.other_key_hint",
            None,
            Order::Password("assistant_openai_key", "assistant_setup.key"),
        ),
        if_offered(value(table::ASSISTANT_OPENAI_MODEL.info(), "assistant.model_hint")),
        Entry::Line,
        Entry::Order(
            "assistant_setup.mcp",
            "menu.hint_assistant_mcp",
            Some(Colour::Red),
            Order::Assistant(AssistantOrder::Servers),
        ),
        Entry::Page(&VOICE, "menu.hint_assistant_voice"),
        Entry::Order(
            "assistant_setup.box_server",
            "menu.hint_assistant_box_server",
            Some(Colour::Yellow),
            Order::Assistant(AssistantOrder::Box),
        ),
    ],
};

static VOICE: Page = Page {
    title: "assistant_setup.voice",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::ASSISTANT_STT_URL.info(), "menu.hint_assistant_stt_url")),
        Entry::Order(
            "assistant_setup.key",
            "assistant.other_key_hint",
            None,
            Order::Password("assistant_stt_key", "assistant_setup.key"),
        ),
        Entry::Value(value(table::ASSISTANT_STT_MODEL.info(), "assistant.model_hint")),
        Entry::Value(value(table::ASSISTANT_STT_LANGUAGE.info(), "menu.hint_assistant_stt_language")),
        Entry::Value(value(table::ASSISTANT_STT_DEVICE.info(), "menu.hint_assistant_stt_device")),
    ],
};

static MEDIA: Page = Page {
    title: "mainsettings.multimedia",
    icon: "multimedia",
    plugins: Integration::List,
    entries: &[
        Entry::Heading("audioplayer.name"),
        folder(table::NETWORK_NFS_AUDIOPLAYERDIR.info(), "menu.hint_audioplayer_defdir"),
        Entry::Value(value(table::AUDIOPLAYER_DISPLAY.info(), "menu.hint_audioplayer_order")),
        Entry::Value(value(table::AUDIOPLAYER_FOLLOW.info(), "menu.hint_audioplayer_follow")),
        Entry::Value(value(table::AUDIOPLAYER_SELECT_TITLE_BY_NAME.info(), "menu.hint_audioplayer_title")),
        Entry::Value(value(table::AUDIOPLAYER_REPEAT_ON.info(), "menu.hint_audioplayer_repeat")),
        Entry::Value(value(table::AUDIOPLAYER_TURNTABLE.info(), "menu.hint_audioplayer_turntable")),
        Entry::Value(value(table::RADIO_GLOW.info(), "menu.hint_audioplayer_radio_glow")),
        Entry::Value(value(table::INETRADIO_AUTOSTART.info(), "menu.hint_inetradio_autostart")),
        Entry::Value(value(table::AUDIOPLAYER_ENABLE_SC_METADATA.info(), "menu.hint_audioplayer_sc_metadata")),
        Entry::Heading("mainmenu.movieplayer"),
        Entry::Value(value(table::MOVIEPLAYER_STILLS.info(), "films.stills_hint")),
        Entry::Heading("pictureviewer.head"),
        folder(table::NETWORK_NFS_PICTUREDIR.info(), "menu.hint_pictureviewer_defdir"),
        Entry::Value(value(table::PICVIEWER_SLIDE_TIME.info(), "menu.hint_pictureviewer_slide_time")),
        Entry::Heading("cast.head"),
        Entry::Value(value(table::RENDERER.info(), "cast.setting_hint")),
        Entry::Heading("filebrowser.head"),
        Entry::Value(value(table::FILEBROWSER_DENYDIRECTORYLEAVE.info(), "menu.hint_filebrowser_denydirectoryleave")),
        Entry::Value(value(table::FILEBROWSER_SHOWRIGHTS.info(), "menu.hint_filebrowser_showrights")),
    ],
};

pub(super) static SETTINGS: Page = Page {
    title: "mainsettings.head",
    icon: "settings",
    plugins: Integration::Settings,
    entries: &[
        Entry::Page(&PICTURE, "menu.hint_video"),
        Entry::Page(&AUDIO, "menu.hint_audio"),
        Entry::Page(&RECORDING, "menu.hint_recording"),
        Entry::Page(&NETWORK, "menu.hint_network"),
        Entry::Order("hdd_settings", "menu.hint_hdd", None, Order::Open(Form::Drives)),
        Entry::Page(&LANGUAGE, "menu.hint_language"),
        Entry::Page(&OSD, "menu.hint_osd"),
        Entry::Page(&KEYS, "menu.hint_keys"),
        Entry::Order("mainsettings.lcd", "menu.hint_vfd", None, Order::Open(Form::Displays)),
        Entry::Line,
        Entry::Page(&GENERAL, "menu.hint_misc_general"),
        Entry::Page(&ENERGY, "menu.hint_misc_energy"),
        Entry::Page(&CHANNELS, "menu.hint_misc_channellist"),
        Entry::Page(&START, "menu.hint_misc_zapit"),
        Entry::Page(&WEB_TV, "menu.hint_webtv_setup"),
        Entry::Page(&WEB_RADIO, "menu.hint_webradio_setup"),
        Entry::Page(&GUIDE, "menu.hint_misc_epg"),
        Entry::Page(&MEDIA, "menu.hint_media"),
        Entry::Page(&ASSISTANT, "assistant.settings_hint"),
        Entry::Page(&CEC, "menu.hint_misc_cec"),
        Entry::Line,
        Entry::Page(&MANAGE, "menu.hint_manage_settings"),
    ],
};

pub(super) static NETWORK: Page = Page {
    title: "mainsettings.network",
    icon: "network",
    plugins: Integration::Network,
    entries: &[
        Entry::Order("network.addresses", "network.addresses_hint", Some(Colour::Red), Order::Net(NetOrder::Addresses)),
        Entry::Order("networkmenu.wlan", "menu.hint_net_wlan", Some(Colour::Green), Order::Net(NetOrder::Wlan)),
        Entry::Order(
            "networkmenu.bluetooth",
            "menu.hint_net_bluetooth",
            Some(Colour::Yellow),
            Order::Net(NetOrder::Bluetooth),
        ),
        Entry::Order("networkmenu.httpd", "menu.hint_net_httpd", None, Order::Net(NetOrder::Web(WebOrder::Open))),
        Entry::Order("networkmenu.mount", "menu.hint_net_mount", None, Order::Net(NetOrder::Volume(VolumeOrder::Open))),
        Entry::Value(value(table::STREAMING_PORT.info(), "stream.port_hint")),
        Entry::Page(&PROXY, "network.proxy_hint"),
        Entry::Line,
        Entry::Order("networkmenu.test", "menu.hint_net_test", Some(Colour::Blue), Order::Net(NetOrder::Check)),
        Entry::Order("networkmenu.show", "menu.hint_net_show", None, Order::Net(NetOrder::Show)),
    ],
};

static PROXY: Page = Page {
    title: "flashupdate.proxyserver_sep",
    icon: "network",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::SOFTUPDATE_PROXYSERVER.info(), "network.proxy_hint")),
        Entry::Value(value(table::SOFTUPDATE_PROXYUSERNAME.info(), "network.proxy_hint")),
        Entry::Order(
            "flashupdate.proxypassword",
            "network.proxy_hint",
            None,
            Order::Password("softupdate_proxypassword", "flashupdate.proxypassword"),
        ),
    ],
};

pub(super) static SERVICE: Page = Page {
    title: "servicemenu.head",
    icon: "settings",
    plugins: Integration::Service,
    entries: &[
        Entry::Order("satsetup.fe_setup", "menu.hint_scan_fesetup", Some(Colour::Red), Order::Tuners),
        Entry::Order("servicemenu.scants", "menu.hint_service_scan", Some(Colour::Green), Order::Scan),
        Entry::Order("servicemenu.reload", "menu.hint_reload_channels", Some(Colour::Yellow), Order::ReloadLists),
        Entry::Order("bouqueteditor.name", "menu.hint_bedit", Some(Colour::Blue), Order::Bouquets),
        Entry::Order("reset_channels", "menu.hint_delete_channels", None, Order::DeleteChannels(false, false)),
        Entry::Order("reset_removed", "menu.hint_delete_removed", None, Order::DeleteChannels(true, true)),
        Entry::Line,
        Entry::Order("servicemenu.restart", "menu.hint_soft_restart", None, Order::Exit(Exit::Restart, false)),
        Entry::Order("servicemenu.getplugins", "menu.hint_reload_plugins", None, Order::ReloadPlugins),
        Entry::Line,
        Entry::Page(&INFORMATION, "menu.hint_info"),
        Entry::Page(&SOFTWARE, "menu.hint_sw_update"),
    ],
};

/// Only on boxes with slots for several images.
pub(crate) static SOFTWARE: Page = Page {
    title: "servicemenu.update",
    icon: "update",
    plugins: Integration::Software,
    entries: &[
        Entry::Order(
            "flashupdate.checkupdate_internet",
            "menu.hint_softupdate_check",
            Some(Colour::Red),
            Order::OnlineImages,
        ),
        Entry::Order(
            "flashupdate.checkupdate_local",
            "menu.hint_softupdate_check_local",
            Some(Colour::Green),
            Order::LocalImage,
        ),
        Entry::Order("flashupdate.boot_slot", "menu.hint_boot_slot", Some(Colour::Blue), Order::Slots),
        Entry::Page(&UPDATE_SETTINGS, "menu.hint_softupdate_settings"),
    ],
};

pub(super) static UPDATE_SETTINGS: Page = Page {
    title: "flashupdate.settings",
    icon: "update",
    plugins: Integration::List,
    entries: &[
        folder(table::UPDATE_DIR.info(), "update.dir_hint"),
        Entry::Value(Value {
            chosen: Chosen::File(&["conf", "urls"]),
            ..value(table::SOFTUPDATE_URL_FILE.info(), "update.addresses_hint")
        }),
        Entry::Value(value(table::SOFTUPDATE_AUTOCHECK.info(), "menu.hint_auto_update_check")),
    ],
};

static INFORMATION: Page = Page {
    title: "messagebox.info",
    icon: "info",
    plugins: Integration::Information,
    entries: &[
        Entry::Order("servicemenu.imageinfo", "menu.hint_imageinfo", Some(Colour::Red), Order::Tell(Kind::Image)),
        Entry::Order("extra.dboxinfo", "menu.hint_dboxinfo", Some(Colour::Green), Order::Tell(Kind::Box)),
        Entry::Order("streaminfo.head", "menu.hint_streaminfo", Some(Colour::Yellow), Order::Tell(Kind::Channel)),
    ],
};

pub(crate) static PICTURE: Page = Page {
    title: "mainsettings.video",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::VIDEO_43MODE.info(), "menu.hint_video_43mode")),
        Entry::Value(value(table::VIDEO_FORMAT.info(), "menu.hint_video_format")),
        Entry::Resolution,
        Entry::Value(value(table::PIP_CORNER.info(), "pip.corner_hint")),
        percent(table::PIP_SIZE.info(), "pip.size_hint"),
    ],
};

static AUDIO: Page = Page {
    title: "mainsettings.audio",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::AUDIO_OUTPUT.info(), "menu.hint_audio_output")),
        Entry::Value(value(table::AUDIO_DOLBY_DIGITAL.info(), "menu.hint_audio_dd")),
        Entry::Value(value(table::CURRENT_VOLUME_STEP.info(), "menu.hint_audio_volstep")),
        Entry::Value(Value {
            names: &[(-1, "audiomenu.volume_last_used")],
            ..value(table::START_VOLUME.info(), "menu.hint_audio_volstart")
        }),
        Entry::Heading("audiomenu.volume_adjustment"),
        percent(table::AUDIO_VOLUME_PERCENT_AC3.info(), "menu.hint_audio_adjust_vol_ac3"),
        percent(table::AUDIO_VOLUME_PERCENT_PCM.info(), "menu.hint_audio_adjust_vol_pcm"),
        Entry::Order(
            "audiomenu.volume_adjustment_clear",
            "menu.hint_audio_adjust_vol_clear",
            None,
            Order::ForgetLoudness,
        ),
    ],
};

static RECORDING: Page = Page {
    title: "mainsettings.recording",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        folder(table::NETWORK_NFS_RECORDINGDIR.info(), "menu.hint_record_dir"),
        Entry::Value(value(table::RECORDING_SAVE_IN_CHANNELDIR.info(), "menu.hint_record_chandir")),
        Entry::Value(value(table::RECORDINGMENU_FILENAME_TEMPLATE.info(), "recordingmenu.filename_template_hint2")),
        Entry::Value(Value { unit: "unit.short.hour", ..value(table::RECORD_HOURS.info(), "menu.hint_record_time") }),
        Entry::Value(value(table::RECORDING_EPG_FOR_END.info(), "menu.hint_record_end")),
        Entry::Value(value(table::RECORDING_SLOW_WARNING.info(), "menu.hint_record_slow_warn")),
        Entry::Value(value(table::RECORDING_ALREADY_FOUND_CHECK.info(), "menu.hint_record_already_found_check")),
        Entry::Value(value(table::RECORDING_STARTSTOP_MSG.info(), "menu.hint_record_startstop_msg")),
        Entry::Value(value(table::RECORDING_MARK_ADS.info(), "menu.hint_record_mark_ads")),
        Entry::Value(value(table::RECORDING_LIBRARY.info(), "recording.library_hint")),
        Entry::Value(value(table::AUTO_COVER.info(), "menu.hint_record_auto_cover")),
        Entry::Value(Value {
            active: |s| s.get(table::AUTO_COVER),
            ..value(table::TMDB_ENABLED.info(), "menu.hint_tmdb_enabled")
        }),
        Entry::Page(&TIMESHIFT, "menu.hint_record_timeshift"),
        Entry::Order(
            "timersettings.separator",
            "menu.hint_record_timer",
            Some(Colour::Yellow),
            Order::Open(Form::Timer(super::timer_page::Page::Options)),
        ),
        Entry::Order("recordingmenu.apids", "menu.hint_record_apids", None, Order::Open(Form::Tracks)),
        Entry::Heading("recordingmenu.data_pids"),
        Entry::Value(value(table::RECORDINGMENU_STREAM_VTXT_PID.info(), "menu.hint_record_data_vtxt")),
        Entry::Value(value(table::RECORDINGMENU_STREAM_SUBTITLE_PIDS.info(), "menu.hint_record_data_dvbsub")),
    ],
};

static TIMESHIFT: Page = Page {
    title: "recordingmenu.timeshift",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        folder(table::TIMESHIFTDIR.info(), "menu.hint_record_tdir"),
        Entry::Value(value(table::TIMESHIFT_PAUSE.info(), "menu.hint_record_timeshift_pause")),
        Entry::Value(Value {
            unit: "unit.short.second",
            ..value(table::TIMESHIFT_AUTO.info(), "menu.hint_record_timeshift_auto")
        }),
        Entry::Value(Value {
            unit: "unit.short.hour",
            ..value(table::TIMESHIFT_HOURS.info(), "menu.hint_record_time_ts")
        }),
    ],
};

pub(super) static LANGUAGE: Page = Page {
    title: "mainsettings.language",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Language,
        Entry::Zone,
        Entry::Heading("audiomenu.pref_lang_head"),
        Entry::Value(value(table::AUTO_LANG.info(), "menu.hint_auto_lang")),
        Entry::Value(value(table::AUDIO_DESCRIPTION.info(), "menu.hint_audio_description")),
        Entry::Dear("pref_lang", "audiomenu.pref_lang", 0),
        Entry::Dear("pref_lang", "audiomenu.pref_lang", 1),
        Entry::Dear("pref_lang", "audiomenu.pref_lang", 2),
        Entry::Heading("audiomenu.pref_subs_head"),
        Entry::Value(value(table::AUTO_SUBS.info(), "menu.hint_auto_subs")),
        Entry::Dear("pref_subs", "audiomenu.pref_subs", 0),
        Entry::Dear("pref_subs", "audiomenu.pref_subs", 1),
        Entry::Dear("pref_subs", "audiomenu.pref_subs", 2),
    ],
};

pub(super) static OSD: Page = Page {
    title: "mainsettings.osd",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Page(&THEMES, "menu.hint_colors"),
        Entry::Page(&FONTS, "menu.hint_fonts"),
        Entry::Page(&MENUS, "menu.hint_menus"),
        Entry::Page(&WINDOWS, "menu.hint_window_size"),
        Entry::Order("shown.title", "shown.hint", None, Order::Open(Form::Shown)),
        Entry::Page(&AREA, "menu.hint_screensetup"),
        Entry::Page(&BARS, "menu.hint_progressbar"),
        Entry::Page(&VOLUME, "menu.hint_volume"),
        Entry::Page(&SCREEN_CLOCK, "menu.hint_infoclock_setup"),
        Entry::Page(&INFO, "menu.hint_infobar_setup"),
        Entry::Page(&LIST, "menu.hint_channellist_setup"),
        Entry::Page(&SAVER, "menu.hint_screensaver_setup"),
        Entry::Page(&SCREENSHOT, "menu.hint_screenshot_setup"),
        Entry::Heading("eventlist.name"),
        Entry::Value(value(table::EVENTLIST_ADDITIONAL.info(), "menu.hint_eventlist_additional")),
        Entry::Value(value(table::EVENTLIST_EPGPLUS.info(), "timeline.hint")),
        Entry::Heading("colormenu.timing"),
        time(table::TIMING_MENU.info(), "menu.hint_osd_timing"),
        time(table::TIMING_CHANLIST.info(), "menu.hint_osd_timing"),
        time(table::TIMING_EPG.info(), "menu.hint_osd_timing"),
        time(table::TIMING_NUMERICZAP.info(), "menu.hint_osd_timing"),
        time(table::TIMING_STATIC_MESSAGES.info(), "menu.hint_timeouts_static_messages"),
        time(table::TIMING_POPUP_MESSAGES.info(), "menu.hint_osd_timing"),
        Entry::Order("options.default", "menu.hint_timeouts", None, Order::OldTimes),
    ],
};

static INFO: Page = Page {
    title: "miscsettings.infobar",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        time(table::TIMING_INFOBAR_TV.info(), "menu.hint_osd_behavior_infobar"),
        time(table::TIMING_INFOBAR_RADIO.info(), "menu.hint_osd_behavior_infobar"),
        time(table::TIMING_INFOBAR_MEDIA_VIDEO.info(), "menu.hint_osd_behavior_infobar"),
        Entry::Value(value(table::INFOBAR_SHOW.info(), "menu.hint_infobar_on_epg")),
        Entry::Value(value(table::SCRAMBLED_MESSAGE.info(), "menu.hint_scrambled_message")),
        Entry::Line,
        Entry::Value(value(table::INFOBAR_SHOW_CHANNELLOGO.info(), "menu.hint_infobar_logo")),
        folder(table::LOGO_HDD_DIR.info(), "menu.hint_infobar_logo_dir"),
        Entry::Value(value(table::INFOBAR_SAT_DISPLAY.info(), "menu.hint_infobar_sat")),
        Entry::Value(value(table::INFOBAR_PROGRESSBAR.info(), "menu.hint_progressbar_infobar_position")),
        Entry::Line,
        Entry::Value(value(table::INFOBAR_BUTTONS_USERTITLE.info(), "menu.hint_infobar_buttons_usertitle")),
        Entry::Value(value(table::INFOBAR_CASYSTEM_DISPLAY.info(), "menu.hint_infobar_casys")),
        Entry::Value(Value {
            active: |s| s.get(table::INFOBAR_CASYSTEM_DISPLAY) < 2,
            ..value(table::INFOBAR_CASYSTEM_FRAME.info(), "menu.hint_infobar_casys_frame")
        }),
        Entry::Value(value(table::INFOBAR_SHOW_SYSFS_HDD.info(), "menu.hint_infobar_filesys")),
        Entry::Value(Value {
            active: |s| s.get(table::INFOBAR_SHOW_SYSFS_HDD),
            ..value(table::HDD_STATFS_MODE.info(), "menu.hint_hdd_statfs")
        }),
        Entry::Value(value(table::INFOBAR_SHOW_TUNER.info(), "menu.hint_infobar_tuner")),
        Entry::Value(value(table::INFOBAR_SHOW_RES.info(), "menu.hint_infobar_res")),
        Entry::Value(value(table::INFOBAR_SHOW_DD_AVAILABLE.info(), "menu.hint_infobar_dd")),
        Entry::Value(value(table::RADIOTEXT_ENABLE.info(), "radio.text_hint")),
    ],
};

static LIST: Page = Page {
    title: "miscsettings.channellist",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::CHANNELLIST_ADDITIONAL.info(), "menu.hint_channellist_additional")),
        Entry::Value(value(table::CHANNELLIST_SHOW_INFOBOX.info(), "menu.hint_channellist_show_infobox")),
        Entry::Value(Value {
            active: |s| s.get(table::CHANNELLIST_SHOW_INFOBOX),
            ..value(table::CHANNELLIST_FOOT.info(), "menu.hint_channellist_foot")
        }),
        Entry::Value(value(table::CHANNELLIST_SHOW_CHANNELLOGO.info(), "menu.hint_channellist_show_channellogo")),
        Entry::Value(value(table::CHANNELLIST_SHOW_EVENTLOGO.info(), "menu.hint_channellist_show_eventlogo")),
        Entry::Value(value(table::CHANNELLIST_SHOW_NUMBERS.info(), "menu.hint_channellist_show_channelnumber")),
        Entry::Value(value(table::CHANNELLIST_SHOW_RES_ICON.info(), "menu.hint_channellist_show_res_icon")),
        Entry::Value(value(table::CHANNELLIST_EPGTEXT_ALIGNMENT.info(), "menu.hint_channellist_epg_align")),
        Entry::Value(value(table::CHANNELLIST_NUMERIC_ADJUST.info(), "menu.hint_numeric_adjust")),
        Entry::Value(value(table::ENABLE_SDT.info(), "menu.hint_channellist_enablesdt")),
    ],
};

static VOLUME: Page = Page {
    title: "miscsettings.volume",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::VOLUME_POS.info(), "menu.hint_volume_pos")),
        Entry::Value(value(table::VOLUME_SIZE.info(), "menu.hint_volume_size")),
        Entry::Value(value(table::VOLUME_DIGITS.info(), "menu.hint_volume_digits")),
        Entry::Value(value(table::SHOW_MUTE_ICON.info(), "menu.hint_show_mute_icon")),
        time(table::TIMING_VOLUMEBAR.info(), "menu.hint_osd_timing"),
    ],
};

fn has_clock(settings: &Settings) -> bool {
    settings.get(table::MODE_CLOCK)
}

static SCREEN_CLOCK: Page = Page {
    title: "miscsettings.infoclock",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::MODE_CLOCK.info(), "menu.hint_clock_mode")),
        Entry::Line,
        Entry::Value(Value { active: has_clock, ..value(table::INFO_CLOCK_FONT_SIZE.info(), "menu.hint_clock_size") }),
        Entry::Value(Value { active: has_clock, ..value(table::INFO_CLOCK_SECONDS.info(), "menu.hint_clock_seconds") }),
        Entry::Value(Value {
            active: has_clock,
            ..value(table::INFO_CLOCK_BACKGROUND.info(), "menu.hint_clock_background")
        }),
    ],
};

/// Part of a colour.
const fn part(setting: &'static Setting) -> Entry {
    percent(setting, "colorchooser.hint")
}

macro_rules! colours {
    ($($page:ident: $title:literal, $colour:ident [$($at:literal)*];)*) => {
        $(static $page: Page = Page {
            title: $title,
            icon: "settings",
            plugins: Integration::List,
            entries: &[$(part(look::$colour.0[$at])),*],
        };)*
    };
}

// only surfaces let something shine through
colours! {
    HEAD: "colormenu.background", HEAD [0 1 2 3];
    HEAD_TEXT: "colormenu.textcolor", HEAD_TEXT [0 1 2];
    CONTENT: "colormenu.background", CONTENT [0 1 2 3];
    CONTENT_TEXT: "colormenu.textcolor", CONTENT_TEXT [0 1 2];
    INACTIVE: "colormenu.background", INACTIVE [0 1 2 3];
    INACTIVE_TEXT: "colormenu.textcolor", INACTIVE_TEXT [0 1 2];
    SELECTED: "colormenu.background", SELECTED [0 1 2 3];
    SELECTED_TEXT: "colormenu.textcolor", SELECTED_TEXT [0 1 2];
    FOOT: "colormenu.background", FOOT [0 1 2 3];
    FOOT_TEXT: "colormenu.textcolor", FOOT_TEXT [0 1 2];
    INFOBAR: "colormenu.background", INFOBAR [0 1 2 3];
    INFOBAR_TEXT: "colormenu.textcolor", INFOBAR_TEXT [0 1 2];
    DESCRIPTION: "colormenu.channellist_description_text", DESCRIPTION [0 1 2];
    EVENTS: "miscsettings.colored_events", EVENTS [0 1 2];
    CLOCK: "colormenu.clock_textcolor", CLOCK [0 1 2];
    SHADOW: "colormenu.shadow_color", SHADOW [0 1 2 3];
    BAR_ACTIVE: "colormenu.progressbar_active", BAR_ACTIVE [0 1 2];
    BAR_PASSIVE: "colormenu.progressbar_passive", BAR_PASSIVE [0 1 2];
}

static THEMES: Page = Page {
    title: "colormenu.menucolors",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Order("colormenu.themeselect", "menu.hint_theme", Some(Colour::Red), Order::Theme(ThemeOrder::List)),
        Entry::Heading("colormenusetup.menuhead"),
        Entry::Page(&HEAD, "menu.hint_head_back"),
        Entry::Page(&HEAD_TEXT, "menu.hint_head_textcolor"),
        Entry::Value(value(look::HEAD_GRADIENT.info(), "menu.hint_color_gradient")),
        Entry::Heading("colormenusetup.menucontent"),
        Entry::Page(&CONTENT, "menu.hint_content_back"),
        Entry::Page(&CONTENT_TEXT, "menu.hint_content_textcolor"),
        Entry::Heading("colormenusetup.menucontent_inactive"),
        Entry::Page(&INACTIVE, "menu.hint_inactive_back"),
        Entry::Page(&INACTIVE_TEXT, "menu.hint_inactive_textcolor"),
        Entry::Heading("colormenusetup.menucontent_selected"),
        Entry::Page(&SELECTED, "menu.hint_selected_back"),
        Entry::Page(&SELECTED_TEXT, "menu.hint_selected_text"),
        Entry::Heading("colormenusetup.menufoot"),
        Entry::Page(&FOOT, "menu.hint_foot_back"),
        Entry::Page(&FOOT_TEXT, "menu.hint_foot_textcolor"),
        Entry::Value(value(look::FOOT_GRADIENT.info(), "menu.hint_color_gradient")),
        Entry::Heading("colorstatusbar.text"),
        Entry::Page(&INFOBAR, "menu.hint_infobar_back"),
        Entry::Page(&INFOBAR_TEXT, "menu.hint_infobar_textcolor"),
        Entry::Heading("colorthememenu.misc"),
        Entry::Page(&DESCRIPTION, "menu.hint_color_channellist_description_text"),
        Entry::Page(&EVENTS, "menu.hint_colored_events_textcolor"),
        Entry::Value(value(look::EVENTS_IN_LIST.info(), "menu.hint_colored_events")),
        Entry::Value(value(look::EVENTS_IN_INFOBAR.info(), "menu.hint_colored_events")),
        Entry::Page(&CLOCK, "menu.hint_clock_textcolor"),
        Entry::Page(&SHADOW, "menu.hint_colors_shadow"),
        Entry::Value(value(look::ROUND.info(), "menu.hint_rounded_corners")),
        Entry::Value(Value {
            names: &[(0, "options.off")],
            unit: "%",
            step: 5,
            ..value(look::VIDEO_DIM.info(), "menu.hint_video_dim")
        }),
    ],
};

fn saves_screen(settings: &Settings) -> bool {
    settings.get(table::SCREENSAVER_DELAY) != 0
}

fn saves_by_pictures(settings: &Settings) -> bool {
    saves_screen(settings) && settings.get(table::SCREENSAVER_MODE) == 0
}

static SAVER: Page = Page {
    title: "screensaver.menu",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(Value {
            names: &[(0, "options.off")],
            unit: "unit.short.minute",
            ..value(table::SCREENSAVER_DELAY.info(), "menu.hint_screensaver_delay")
        }),
        Entry::Value(Value {
            active: saves_screen,
            ..value(table::SCREENSAVER_MODE.info(), "menu.hint_screensaver_mode")
        }),
        Entry::Value(Value {
            names: &[(0, "options.off")],
            unit: "unit.short.second",
            active: saves_screen,
            ..value(table::SCREENSAVER_TIMEOUT.info(), "menu.hint_screensaver_timeout")
        }),
        Entry::Value(Value {
            active: saves_by_pictures,
            chosen: Chosen::Folder,
            ..value(table::SCREENSAVER_DIR.info(), "menu.hint_screensaver_dir")
        }),
        Entry::Value(Value {
            active: saves_by_pictures,
            ..value(table::SCREENSAVER_RANDOM.info(), "menu.hint_screensaver_random")
        }),
        Entry::Value(Value {
            active: saves_by_pictures,
            ..value(table::AUDIOPLAYER_COVER_AS_SCREENSAVER.info(), "menu.hint_audioplayer_cover_as_screensaver")
        }),
        Entry::Value(Value {
            active: saves_screen,
            ..value(table::SCREENSAVER_MODE_TEXT.info(), "menu.hint_screensaver_enable_text_info")
        }),
    ],
};

static SCREENSHOT: Page = Page {
    title: "screenshot.menu",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        folder(table::SCREENSHOT_DIR.info(), "menu.hint_screenshot_dir"),
        Entry::Value(value(table::SCREENSHOT_COUNT.info(), "menu.hint_screenshot_count")),
        Entry::Value(value(table::SCREENSHOT_FORMAT.info(), "menu.hint_screenshot_format")),
        Entry::Value(value(table::SCREENSHOT_VIDEO.info(), "menu.hint_screenshot_video")),
        Entry::Value(value(table::SCREENSHOT_COVER.info(), "menu.hint_screenshot_cover")),
    ],
};

static MENUS: Page = Page {
    title: "settings.menus",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::MENU_POS.info(), "menu.hint_menu_pos")),
        Entry::Value(value(table::SHOW_MENU_HINTS.info(), "menu.hint_menu_hints")),
        Entry::Value(value(table::MENU_NUMBERS.info(), "menu.hint_menu_numbers")),
        Entry::Line,
        Entry::Value(value(table::SPEECH_ENABLED.info(), "menu.hint_speech")),
        Entry::Value(Value {
            active: |s| s.get(table::SPEECH_ENABLED),
            ..value(table::SPEECH_RATE.info(), "menu.hint_speech_rate")
        }),
    ],
};

static WINDOWS: Page = Page {
    title: "window_size",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        percent(table::WINDOW_WIDTH.info(), "menu.hint_window_size"),
        percent(table::WINDOW_HEIGHT.info(), "menu.hint_window_size"),
    ],
};

/// The border of the picture is shown with it.
pub(super) static AREA: Page = Page {
    title: "videomenu.screensetup",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::MARGIN_LEFT.info(), "menu.hint_screensetup")),
        Entry::Value(value(table::MARGIN_TOP.info(), "menu.hint_screensetup")),
        Entry::Value(value(table::MARGIN_RIGHT.info(), "menu.hint_screensetup")),
        Entry::Value(value(table::MARGIN_BOTTOM.info(), "menu.hint_screensetup")),
    ],
};

static FONTS: Page = Page {
    title: "fontmenu.head",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(Value {
            chosen: Chosen::File(&["ttf", "otf"]),
            ..value(table::FONT_FILE.info(), "menu.hint_font_gui")
        }),
        Entry::Value(Value {
            chosen: Chosen::File(&["ttf", "otf"]),
            ..value(table::FONT_FILE_MONOSPACE.info(), "menu.hint_font_ttx")
        }),
        Entry::Heading("fontmenu.scaling"),
        percent(table::FONT_SCALING_X.info(), "menu.hint_font_scaling"),
        percent(table::FONT_SCALING_Y.info(), "menu.hint_font_scaling"),
        Entry::Heading("fontmenu.sizes"),
        Entry::Page(&SIZES_MENU, "menu.hint_menu_fonts"),
        Entry::Page(&SIZES_CHANNELS, "menu.hint_channellist_fonts"),
        Entry::Page(&SIZES_EVENTS, "menu.hint_eventlist_fonts"),
        Entry::Page(&SIZES_EPG, "menu.hint_epg_fonts"),
        Entry::Page(&SIZES_BAR, "menu.hint_infobar_fonts"),
        Entry::Page(&SIZES_MESSAGES, "menu.hint_message_fonts"),
    ],
};

macro_rules! sizes {
    ($($page:ident: $title:literal, $group:literal [$($size:ident)*];)*) => {
        $(static $page: Page = Page {
            title: $title,
            icon: "settings",
            plugins: Integration::List,
            entries: &[
                $(Entry::Value(value(table::$size.info(), "menu.hint_fonts")),)*
                Entry::Line,
                Entry::Order("options.default", "options.hint_default", Some(Colour::Red), Order::DefaultSizes($group)),
            ],
        };)*
    };
}

sizes! {
    SIZES_MENU: "fontmenu.menu", "fontsize.menu" [FONTSIZE_MENU_TITLE FONTSIZE_MENU FONTSIZE_MENU_FOOT FONTSIZE_MENU_HINT];
    SIZES_CHANNELS: "fontmenu.channellist", "fontsize.channel" [FONTSIZE_CHANNELLIST FONTSIZE_CHANNELLIST_DESCR FONTSIZE_CHANNELLIST_NUMBER FONTSIZE_CHANNELLIST_EVENT];
    SIZES_EVENTS: "fontmenu.eventlist", "fontsize.eventlist" [FONTSIZE_EVENTLIST_ITEMLARGE FONTSIZE_EVENTLIST_ITEMSMALL FONTSIZE_EVENTLIST_DATETIME FONTSIZE_EVENTLIST_EVENT];
    SIZES_EPG: "fontmenu.epg", "fontsize.epg" [FONTSIZE_EPG_INFO1 FONTSIZE_EPG_INFO2 FONTSIZE_EPG_DATE];
    SIZES_BAR: "fontmenu.infobar", "fontsize.infobar" [FONTSIZE_INFOBAR_NUMBER FONTSIZE_INFOBAR_CHANNAME FONTSIZE_INFOBAR_INFO FONTSIZE_INFOBAR_SMALL];
    SIZES_MESSAGES: "fontmenu.messages", "fontsize.message" [FONTSIZE_MESSAGE_TEXT];
}

static BARS: Page = Page {
    title: "miscsettings.progressbar",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(look::BAR_DESIGN.info(), "menu.hint_progressbar_color")),
        Entry::Value(value(look::BAR_DESIGN_LISTS.info(), "menu.hint_progressbar_color")),
        Entry::Value(value(look::BAR_GRADIENT.info(), "menu.hint_progressbar_gradient")),
        Entry::Heading("miscsettings.progressbar_timescale"),
        percent(look::BAR_RED.info(), "menu.hint_progressbar_timescale_red"),
        percent(look::BAR_YELLOW.info(), "menu.hint_progressbar_timescale_yellow"),
        percent(look::BAR_GREEN.info(), "menu.hint_progressbar_timescale_green"),
        Entry::Value(value(look::BAR_INVERTED.info(), "menu.hint_progressbar_timescale_invert")),
        Entry::Heading("miscsettings.progressbar_design_4"),
        Entry::Page(&BAR_ACTIVE, "menu.hint_progressbar_active"),
        Entry::Page(&BAR_PASSIVE, "menu.hint_progressbar_passive"),
    ],
};

const fn percent(setting: &'static Setting, hint: &'static str) -> Entry {
    Entry::Value(Value { step: 5, unit: "unit.percent", ..value(setting, hint) })
}

/// The settings the viewer may have from before, for the first start.
pub(super) static KNOWN: Page = Page {
    title: "mainsettings.manage",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Order(
            "extra.loadconfig",
            "menu.hint_load",
            Some(Colour::Red),
            Order::Manage(ManageOrder::Load(What::Settings)),
        ),
        Entry::Order(
            "settings.restore",
            "menu.hint_restore",
            Some(Colour::Green),
            Order::Manage(ManageOrder::Load(What::System)),
        ),
    ],
};

static MANAGE: Page = Page {
    title: "mainsettings.manage",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Order(
            "extra.saveconfig",
            "menu.hint_saveas",
            Some(Colour::Red),
            Order::Manage(ManageOrder::Save(What::Settings)),
        ),
        Entry::Order(
            "extra.loadconfig",
            "menu.hint_load",
            Some(Colour::Green),
            Order::Manage(ManageOrder::Load(What::Settings)),
        ),
        Entry::Line,
        Entry::Order(
            "settings.backup",
            "menu.hint_backup",
            Some(Colour::Yellow),
            Order::Manage(ManageOrder::Save(What::System)),
        ),
        Entry::Order(
            "settings.restore",
            "menu.hint_restore",
            Some(Colour::Blue),
            Order::Manage(ManageOrder::Load(What::System)),
        ),
        Entry::Line,
        Entry::Order("reset_settings", "menu.hint_reset", None, Order::Manage(ManageOrder::Reset(false))),
        Entry::Order("reset_all", "menu.hint_factory", None, Order::Manage(ManageOrder::Reset(true))),
    ],
};

/// The first start asks for it.
pub(super) static REMOTE: Page = Page {
    title: "web.remote.title",
    icon: "settings",
    plugins: Integration::List,
    entries: &[Entry::Value(value(table::REMOTE_COLOURS.info(), "remote.colours_hint"))],
};

static KEYS: Page = Page {
    title: "mainsettings.keybinding",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Order("keybindingmenu.edit", "menu.hint_key_binding", Some(Colour::Red), Order::Open(Form::Bindings)),
        Entry::Order(
            "extra.savekeys",
            "menu.hint_key_save",
            Some(Colour::Green),
            Order::Manage(ManageOrder::Save(What::Keys)),
        ),
        Entry::Order(
            "extra.loadkeys",
            "menu.hint_key_load",
            Some(Colour::Yellow),
            Order::Manage(ManageOrder::Load(What::Keys)),
        ),
        Entry::Line,
        Entry::Value(value(table::REMOTE_COLOURS.info(), "remote.colours_hint")),
        Entry::Value(Value {
            names: &[(0, "options.off")],
            unit: "unit.short.millisecond",
            step: 50,
            ..value(table::KEY_HOLD_DURATION.info(), "menu.hint_longkeypress_duration")
        }),
        Entry::Value(Value {
            unit: "unit.short.millisecond",
            step: 50,
            ..value(table::REPEAT_BLOCKER.info(), "menu.hint_key_repeatblock")
        }),
        Entry::Value(Value {
            unit: "unit.short.millisecond",
            step: 50,
            ..value(table::REPEAT_GENERICBLOCKER.info(), "menu.hint_key_repeatblockgeneric")
        }),
        Entry::Line,
        Entry::Value(value(table::MODE_LEFT_RIGHT_KEY_TV.info(), "menu.hint_key_right")),
        Entry::Order("usermenus.head", "keymenu.hint", Some(Colour::Blue), Order::Open(Form::Keys(None))),
    ],
};

static GENERAL: Page = Page {
    title: "miscsettings.general",
    icon: "settings",
    plugins: Integration::List,
    entries: &[Entry::Value(value(table::POWER_STANDBY.info(), "menu.hint_start_tostandby"))],
};

pub(super) static WEB_TV: Page = Page {
    title: "webtv.head",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::LIVESTREAM_RESOLUTION.info(), "sources.resolution_hint")),
        Entry::Value(value(table::WEBTV_STREAM_RESTART_ATTEMPTS.info(), "sources.restarts_hint")),
        Entry::Line,
        Entry::Value(value(table::WEBTV_XML_AUTO.info(), "sources.auto_hint")),
        Entry::Value(value(table::MAKE_WEBTV_LIST.info(), "menu.hint_make_webtvlist")),
        Entry::Value(value(table::WEBTV_BOX_TUNERS.info(), "menu.hint_webtv_box_tuners")),
        Entry::Value(value(table::WEBTV_DNS_DIAGNOSTICS.info(), "webtv.dns_hint")),
        Entry::Order("webtv.xml", "sources.hint", None, Order::Source(Sources::WebTv, SourceOrder::Open)),
    ],
};

static WEB_RADIO: Page = Page {
    title: "webradio.head",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::WEBRADIO_XML_AUTO.info(), "sources.auto_hint")),
        Entry::Value(value(table::MAKE_WEBRADIO_LIST.info(), "menu.hint_make_webradiolist")),
        Entry::Order("webradio.xml", "sources.hint", None, Order::Source(Sources::WebRadio, SourceOrder::Open)),
    ],
};

static CHANNELS: Page = Page {
    title: "miscsettings.channellist",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::MAKE_HD_LIST.info(), "menu.hint_make_hdlist")),
        Entry::Value(value(table::MAKE_NEW_LIST.info(), "menu.hint_make_newlist")),
        Entry::Value(value(table::MAKE_REMOVED_LIST.info(), "menu.hint_make_removedlist")),
        Entry::Value(value(table::KEEP_CHANNEL_NUMBERS.info(), "menu.hint_keep_numbers")),
        Entry::Line,
        Entry::Value(value(table::ZAP_CYCLE.info(), "menu.hint_zap_cycle")),
        Entry::Value(value(table::BOUQUETLIST_MODE.info(), "menu.hint_bouquetlist_mode")),
        Entry::Value(value(table::SMS_CHANNEL.info(), "menu.hint_sms_channel")),
        Entry::Value(value(table::CHANNELLIST_NEW_ZAP_MODE.info(), "menu.hint_new_zap_mode")),
        Entry::Value(value(table::SHOW_EMPTY_FAVORITES.info(), "menu.hint_channellist_show_empty_favs")),
    ],
};

pub(super) fn has_start_channel(settings: &Settings) -> bool {
    !settings.get(table::USELASTCHANNEL)
}

static START: Page = Page {
    title: "zapitsetup.head",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::USELASTCHANNEL.info(), "menu.hint_last_use")),
        Entry::Start(false, "zapitsetup.last_tv", "menu.hint_last_tv"),
        Entry::Start(true, "zapitsetup.last_radio", "menu.hint_last_radio"),
        Entry::Line,
        Entry::Value(value(table::CHANNEL_MODE_INITIAL.info(), "menu.hint_channellist_mode")),
        Entry::Value(value(table::CHANNEL_MODE_INITIAL_RADIO.info(), "menu.hint_channellist_mode_radio")),
    ],
};

static ENERGY: Page = Page {
    title: "miscsettings.energy",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(Value { inverted: true, ..value(table::SHUTDOWN_REAL.info(), "menu.hint_shutdown_real") }),
        Entry::Value(Value {
            active: has_standby,
            ..value(table::SHUTDOWN_REAL_RCDELAY.info(), "menu.hint_shutdown_rcdelay")
        }),
        Entry::Value(Value {
            names: &[(0, "options.off")],
            unit: "unit.short.minute",
            active: has_standby,
            ..value(table::SHUTDOWN_COUNT.info(), "menu.hint_shutdown_count")
        }),
        Entry::Value(value(table::SHUTDOWN_BLOCK_WHILE_RECORDING.info(), "menu.hint_shutdown_block_recording")),
        Entry::Value(Value {
            names: &[(0, "options.off")],
            unit: "unit.short.minute",
            ..value(table::SHUTDOWN_MIN.info(), "menu.hint_inact_timer")
        }),
        Entry::Value(value(table::SLEEPTIMER_MIN.info(), "menu.hint_sleeptimer_min")),
    ],
};

static GUIDE: Page = Page {
    title: "miscsettings.epg_head",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::EPG_SAVE.info(), "menu.hint_epg_save")),
        Entry::Value(Value {
            active: saves_guide,
            ..value(table::EPG_SAVE_STANDBY.info(), "menu.hint_epg_save_standby")
        }),
        Entry::Value(Value {
            active: saves_guide,
            ..value(table::EPG_SAVE_FREQUENTLY.info(), "menu.hint_epg_save_frequently")
        }),
        Entry::Value(value(table::EPG_READ.info(), "menu.hint_epg_read")),
        Entry::Value(Value {
            active: |s| s.get(table::EPG_READ),
            ..value(table::EPG_READ_FREQUENTLY.info(), "menu.hint_epg_read_frequently")
        }),
        folder(table::EPG_DIR.info(), "menu.hint_epg_dir"),
        Entry::Line,
        Entry::Value(value(table::EPG_CACHE_TIME.info(), "menu.hint_epg_cache")),
        Entry::Value(value(table::EPG_EXTENDEDCACHE_TIME.info(), "menu.hint_epg_extendedcache")),
        Entry::Value(value(table::EPG_OLD_EVENTS.info(), "menu.hint_epg_old_events")),
        Entry::Value(value(table::EPG_MAX_EVENTS.info(), "menu.hint_epg_max_events")),
        Entry::Value(value(table::EPG_SAVE_MODE.info(), "menu.hint_epg_save_mode")),
        Entry::Line,
        Entry::Value(value(table::EPG_SCAN_MODE.info(), "menu.hint_epg_scan_mode")),
        Entry::Value(Value {
            active: |s| s.get(table::EPG_SCAN_MODE) != 0,
            ..value(table::EPG_SCAN.info(), "menu.hint_epg_scan")
        }),
        Entry::Line,
        Entry::Order("xmltv.xml", "menu.hint_xmltv_setup", None, Order::Source(Sources::Guides, SourceOrder::Open)),
    ],
};

static CEC: Page = Page {
    title: "videomenu.hdmi_cec",
    icon: "settings",
    plugins: Integration::List,
    entries: &[
        Entry::Value(value(table::HDMI_CEC_MODE.info(), "menu.hint_cec_mode")),
        Entry::Value(Value { active: has_cec, ..value(table::HDMI_CEC_VOLUME.info(), "menu.hint_cec_volume") }),
        Entry::Value(Value { active: has_cec, ..value(table::HDMI_CEC_VIEW_ON.info(), "menu.hint_cec_view_on") }),
        Entry::Value(Value { active: has_cec, ..value(table::HDMI_CEC_STANDBY.info(), "menu.hint_cec_standby") }),
        Entry::Value(Value { active: has_cec, ..value(table::HDMI_CEC_WAKEUP.info(), "menu.hint_cec_wakeup") }),
        Entry::Value(Value { active: has_cec, ..value(table::HDMI_CEC_SLEEP.info(), "menu.hint_cec_sleep") }),
    ],
};
