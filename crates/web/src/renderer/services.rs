//! What the renderer says of itself.

use super::{DEVICE, KINDS, PATH, escaped};
use crate::tv::Model;
use std::fmt::Write;

/// The variables of a service: name, type, and the values it can have.
type Variable = (&'static str, &'static str, &'static [&'static str]);
/// The name, then the arguments that go in and those that come out, each with its variable.
type Action = (&'static str, &'static [(&'static str, &'static str)], &'static [(&'static str, &'static str)]);

pub(super) struct Service {
    pub name: &'static str,
    pub kind: &'static str,
    id: &'static str,
    actions: &'static [Action],
    variables: &'static [Variable],
    /// Those that are told when they change.
    evented: &'static [&'static str],
}

const ID: (&str, &str) = ("InstanceID", "A_ARG_TYPE_InstanceID");
const CHANNEL: (&str, &str) = ("Channel", "A_ARG_TYPE_Channel");

static TRANSPORT: Service = Service {
    name: "transport",
    kind: KINDS[0],
    id: "urn:upnp-org:serviceId:AVTransport",
    actions: &[
        (
            "SetAVTransportURI",
            &[ID, ("CurrentURI", "AVTransportURI"), ("CurrentURIMetaData", "AVTransportURIMetaData")],
            &[],
        ),
        (
            "GetMediaInfo",
            &[ID],
            &[
                ("NrTracks", "NumberOfTracks"),
                ("MediaDuration", "CurrentMediaDuration"),
                ("CurrentURI", "AVTransportURI"),
                ("CurrentURIMetaData", "AVTransportURIMetaData"),
                ("NextURI", "NextAVTransportURI"),
                ("NextURIMetaData", "NextAVTransportURIMetaData"),
                ("PlayMedium", "PlaybackStorageMedium"),
                ("RecordMedium", "RecordStorageMedium"),
                ("WriteStatus", "RecordMediumWriteStatus"),
            ],
        ),
        (
            "GetTransportInfo",
            &[ID],
            &[
                ("CurrentTransportState", "TransportState"),
                ("CurrentTransportStatus", "TransportStatus"),
                ("CurrentSpeed", "TransportPlaySpeed"),
            ],
        ),
        (
            "GetPositionInfo",
            &[ID],
            &[
                ("Track", "CurrentTrack"),
                ("TrackDuration", "CurrentTrackDuration"),
                ("TrackMetaData", "CurrentTrackMetaData"),
                ("TrackURI", "CurrentTrackURI"),
                ("RelTime", "RelativeTimePosition"),
                ("AbsTime", "AbsoluteTimePosition"),
                ("RelCount", "RelativeCounterPosition"),
                ("AbsCount", "AbsoluteCounterPosition"),
            ],
        ),
        (
            "GetDeviceCapabilities",
            &[ID],
            &[
                ("PlayMedia", "PossiblePlaybackStorageMedia"),
                ("RecMedia", "PossibleRecordStorageMedia"),
                ("RecQualityModes", "PossibleRecordQualityModes"),
            ],
        ),
        (
            "GetTransportSettings",
            &[ID],
            &[("PlayMode", "CurrentPlayMode"), ("RecQualityMode", "CurrentRecordQualityMode")],
        ),
        ("GetCurrentTransportActions", &[ID], &[("Actions", "CurrentTransportActions")]),
        ("Stop", &[ID], &[]),
        ("Play", &[ID, ("Speed", "TransportPlaySpeed")], &[]),
        ("Pause", &[ID], &[]),
        ("Seek", &[ID, ("Unit", "A_ARG_TYPE_SeekMode"), ("Target", "A_ARG_TYPE_SeekTarget")], &[]),
        ("Next", &[ID], &[]),
        ("Previous", &[ID], &[]),
    ],
    variables: &[
        ("TransportState", "string", &["STOPPED", "PLAYING", "TRANSITIONING", "PAUSED_PLAYBACK", "NO_MEDIA_PRESENT"]),
        ("TransportStatus", "string", &["OK", "ERROR_OCCURRED"]),
        ("PlaybackStorageMedium", "string", &["NONE", "NETWORK"]),
        ("RecordStorageMedium", "string", &["NOT_IMPLEMENTED"]),
        ("PossiblePlaybackStorageMedia", "string", &[]),
        ("PossibleRecordStorageMedia", "string", &[]),
        ("CurrentPlayMode", "string", &["NORMAL"]),
        ("TransportPlaySpeed", "string", &["1"]),
        ("RecordMediumWriteStatus", "string", &["NOT_IMPLEMENTED"]),
        ("CurrentRecordQualityMode", "string", &["NOT_IMPLEMENTED"]),
        ("PossibleRecordQualityModes", "string", &[]),
        ("NumberOfTracks", "ui4", &[]),
        ("CurrentTrack", "ui4", &[]),
        ("CurrentTrackDuration", "string", &[]),
        ("CurrentMediaDuration", "string", &[]),
        ("CurrentTrackMetaData", "string", &[]),
        ("CurrentTrackURI", "string", &[]),
        ("AVTransportURI", "string", &[]),
        ("AVTransportURIMetaData", "string", &[]),
        ("NextAVTransportURI", "string", &[]),
        ("NextAVTransportURIMetaData", "string", &[]),
        ("RelativeTimePosition", "string", &[]),
        ("AbsoluteTimePosition", "string", &[]),
        ("RelativeCounterPosition", "i4", &[]),
        ("AbsoluteCounterPosition", "i4", &[]),
        ("CurrentTransportActions", "string", &[]),
        ("LastChange", "string", &[]),
        ("A_ARG_TYPE_SeekMode", "string", &["REL_TIME", "ABS_TIME"]),
        ("A_ARG_TYPE_SeekTarget", "string", &[]),
        ("A_ARG_TYPE_InstanceID", "ui4", &[]),
    ],
    evented: &["LastChange"],
};

static RENDERING: Service = Service {
    name: "rendering",
    kind: KINDS[1],
    id: "urn:upnp-org:serviceId:RenderingControl",
    actions: &[
        ("ListPresets", &[ID], &[("CurrentPresetNameList", "PresetNameList")]),
        ("SelectPreset", &[ID, ("PresetName", "A_ARG_TYPE_PresetName")], &[]),
        ("GetMute", &[ID, CHANNEL], &[("CurrentMute", "Mute")]),
        ("SetMute", &[ID, CHANNEL, ("DesiredMute", "Mute")], &[]),
        ("GetVolume", &[ID, CHANNEL], &[("CurrentVolume", "Volume")]),
        ("SetVolume", &[ID, CHANNEL, ("DesiredVolume", "Volume")], &[]),
    ],
    variables: &[
        ("PresetNameList", "string", &[]),
        ("LastChange", "string", &[]),
        ("Mute", "boolean", &[]),
        ("Volume", "ui2", &[]),
        ("A_ARG_TYPE_Channel", "string", &["Master"]),
        ("A_ARG_TYPE_InstanceID", "ui4", &[]),
        ("A_ARG_TYPE_PresetName", "string", &["FactoryDefaults"]),
    ],
    evented: &["LastChange"],
};

static CONNECTIONS: Service = Service {
    name: "connections",
    kind: KINDS[2],
    id: "urn:upnp-org:serviceId:ConnectionManager",
    actions: &[
        ("GetProtocolInfo", &[], &[("Source", "SourceProtocolInfo"), ("Sink", "SinkProtocolInfo")]),
        ("GetCurrentConnectionIDs", &[], &[("ConnectionIDs", "CurrentConnectionIDs")]),
        (
            "GetCurrentConnectionInfo",
            &[("ConnectionID", "A_ARG_TYPE_ConnectionID")],
            &[
                ("RcsID", "A_ARG_TYPE_RcsID"),
                ("AVTransportID", "A_ARG_TYPE_AVTransportID"),
                ("ProtocolInfo", "A_ARG_TYPE_ProtocolInfo"),
                ("PeerConnectionManager", "A_ARG_TYPE_ConnectionManager"),
                ("PeerConnectionID", "A_ARG_TYPE_ConnectionID"),
                ("Direction", "A_ARG_TYPE_Direction"),
                ("Status", "A_ARG_TYPE_ConnectionStatus"),
            ],
        ),
    ],
    variables: &[
        ("SourceProtocolInfo", "string", &[]),
        ("SinkProtocolInfo", "string", &[]),
        ("CurrentConnectionIDs", "string", &[]),
        ("A_ARG_TYPE_ConnectionStatus", "string", &["OK", "Unknown"]),
        ("A_ARG_TYPE_ConnectionManager", "string", &[]),
        ("A_ARG_TYPE_Direction", "string", &["Input", "Output"]),
        ("A_ARG_TYPE_ProtocolInfo", "string", &[]),
        ("A_ARG_TYPE_ConnectionID", "i4", &[]),
        ("A_ARG_TYPE_AVTransportID", "i4", &[]),
        ("A_ARG_TYPE_RcsID", "i4", &[]),
    ],
    evented: &["SourceProtocolInfo", "SinkProtocolInfo", "CurrentConnectionIDs"],
};

const SERVICES: [&Service; 3] = [&TRANSPORT, &RENDERING, &CONNECTIONS];

const TYPES: [&str; 36] = [
    "video/mp4",
    "video/mpeg",
    "video/mp2t",
    "video/vnd.dlna.mpeg-tts",
    "video/x-matroska",
    "video/x-mkv",
    "video/webm",
    "video/quicktime",
    "video/avi",
    "video/x-msvideo",
    "video/x-ms-wmv",
    "video/x-flv",
    "video/3gpp",
    "application/x-mpegURL",
    "application/vnd.apple.mpegurl",
    "audio/mpeg",
    "audio/mp3",
    "audio/mp4",
    "audio/m4a",
    "audio/x-m4a",
    "audio/aac",
    "audio/flac",
    "audio/x-flac",
    "audio/ogg",
    "application/ogg",
    "audio/opus",
    "audio/wav",
    "audio/x-wav",
    "audio/x-ms-wma",
    "audio/x-matroska",
    "audio/webm",
    "image/jpeg",
    "image/png",
    "image/gif",
    "image/webp",
    "image/bmp",
];

pub(super) fn service(name: &str) -> Option<&'static Service> {
    SERVICES.into_iter().find(|service| service.name == name)
}

pub(super) fn protocols() -> String {
    TYPES.map(|kind| format!("http-get:*:{kind}:*")).join(",")
}

/// What can be done in a state.
pub(super) fn actions(state: &str) -> String {
    match state {
        "PLAYING" => "Pause,Stop,Seek",
        "PAUSED_PLAYBACK" => "Play,Stop,Seek",
        "TRANSITIONING" => "Stop",
        "STOPPED" => "Play",
        _ => "",
    }
    .into()
}

pub(super) fn device(name: &str, model: &Model, uuid: &str) -> String {
    let mut services = String::new();
    for Service { name, kind, id, .. } in SERVICES {
        let _ = write!(
            services,
            "<service><serviceType>{kind}</serviceType><serviceId>{id}</serviceId>\
             <SCPDURL>{PATH}{name}/scpd.xml</SCPDURL><controlURL>{PATH}{name}/control</controlURL>\
             <eventSubURL>{PATH}{name}/events</eventSubURL></service>"
        );
    }
    let or = |text: &str, other: &str| escaped(if text.is_empty() { other } else { text });
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\">\
         <specVersion><major>1</major><minor>0</minor></specVersion><device><deviceType>{DEVICE}</deviceType>\
         <friendlyName>{}</friendlyName><manufacturer>{}</manufacturer><modelName>{}</modelName>\
         <modelDescription>Neutrino</modelDescription><UDN>{uuid}</UDN>\
         <dlna:X_DLNADOC xmlns:dlna=\"urn:schemas-dlna-org:device-1-0\">DMR-1.50</dlna:X_DLNADOC>\
         <serviceList>{services}</serviceList><presentationURL>/</presentationURL></device></root>",
        escaped(name),
        or(&model.vendor, "Neutrino"),
        or(&model.name, "Neutrino"),
    )
}

pub(super) fn description(service: &Service) -> String {
    let mut text = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><scpd xmlns=\"urn:schemas-upnp-org:service-1-0\">\
         <specVersion><major>1</major><minor>0</minor></specVersion><actionList>",
    );
    for (name, into, out) in service.actions {
        let _ = write!(text, "<action><name>{name}</name><argumentList>");
        let all = into.iter().map(|one| (one, "in")).chain(out.iter().map(|one| (one, "out")));
        for ((name, variable), way) in all {
            let _ = write!(
                text,
                "<argument><name>{name}</name><direction>{way}</direction>\
                 <relatedStateVariable>{variable}</relatedStateVariable></argument>"
            );
        }
        text.push_str("</argumentList></action>");
    }
    text.push_str("</actionList><serviceStateTable>");
    for (name, kind, values) in service.variables {
        let events = if service.evented.contains(name) { "yes" } else { "no" };
        let _ = write!(text, "<stateVariable sendEvents=\"{events}\"><name>{name}</name><dataType>{kind}</dataType>");
        if *name == "Volume" {
            text.push_str(
                "<allowedValueRange><minimum>0</minimum><maximum>100</maximum><step>1</step></allowedValueRange>",
            );
        }
        if !values.is_empty() {
            let values: String = values.iter().map(|value| format!("<allowedValue>{value}</allowedValue>")).collect();
            let _ = write!(text, "<allowedValueList>{values}</allowedValueList>");
        }
        text.push_str("</stateVariable>");
    }
    text.push_str("</serviceStateTable></scpd>");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use roxmltree::Document;

    #[test]
    fn every_argument_has_its_variable() {
        for service in SERVICES {
            let known: Vec<&str> = service.variables.iter().map(|(name, ..)| *name).collect();
            for (action, into, out) in service.actions {
                for (_, variable) in into.iter().chain(*out) {
                    assert!(known.contains(variable), "{action}: {variable}");
                }
            }
            assert!(service.evented.iter().all(|name| known.contains(name)));
            assert!(Document::parse(&description(service)).is_ok());
        }
    }
}
