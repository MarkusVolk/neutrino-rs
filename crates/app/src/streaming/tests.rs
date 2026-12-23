use super::*;
use nn_dvb::psi::{Stream as Elementary, VideoCodec};
use std::sync::mpsc::RecvTimeoutError;

const LONG: Duration = Duration::from_secs(10);

#[test]
fn what_clients_ask_for() {
    let parse = |path: &str| Wanted::parse(&format!("GET /{path} HTTP/1.1"));
    assert_eq!(parse(""), Some(Wanted::Current));
    assert_eq!(parse("id=b35803f300012b66"), Some(Wanted::Channel(ChannelId(0xb358_03f3_0001_2b66))));
    let reference = Some(Wanted::Reference(0x03f3_0001_2b66, 192));
    assert_eq!(parse("1:0:19:2B66:3F3:1:C00000:0:0:0:"), reference);
    assert_eq!(parse("1%3a0%3A19:2B66:3F3:1:C00000:0:0:0:"), reference);
    assert_eq!((parse("id="), parse("1:0:19:12B66:3F3:1:C00000:0:0:0:")), (None, None));
    assert_eq!(Wanted::parse("HEAD / HTTP/1.1"), None);
}

#[test]
fn who_says_nothing_gets_nothing() {
    let (sender, news) = mpsc::channel();
    let server = Server::start(0, move |news| drop(sender.send(news))).unwrap();
    let connect = || TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    let mut wrong = connect();
    wrong.write_all(b"HELLO\r\n\r\n").unwrap();
    assert_eq!(wrong.read(&mut [0]).unwrap_or(0), 0);
    let _silent = connect();
    let mut right = connect();
    right.write_all(b"GET /id=12 HTTP/1.1\r\nHost: box\r\n\r\n").unwrap();
    let Ok(News::Asked(_, wanted)) = news.recv_timeout(LONG) else { panic!("nothing asked") };
    assert_eq!(wanted, Wanted::Channel(ChannelId(0x12)));
    drop(server);
}

/// Packets of one PID without an end.
struct Endless(Arc<Mutex<Vec<Vec<u16>>>>);

impl Source for Endless {
    fn set_pids(&mut self, pids: &[u16]) -> io::Result<usize> {
        self.0.lock().unwrap().push(pids.to_vec());
        Ok(0)
    }

    fn read(&mut self, buffer: &mut [u8], _: Duration) -> io::Result<Got> {
        std::thread::sleep(Duration::from_millis(1));
        for packet in buffer.as_chunks_mut::<PACKET>().0 {
            packet.fill(7);
            packet[..4].copy_from_slice(&[0x47, 1, 0, 0x10]);
        }
        Ok(Got::Data(buffer.len()))
    }
}

fn pmt(audio: u16) -> Pmt {
    let stream = |kind, pid| Elementary { kind, pid, info: Vec::new() };
    let track = nn_dvb::psi::Audio {
        pid: audio,
        codec: nn_dvb::psi::AudioCodec::Mpeg,
        language: "deu".into(),
        description: false,
        receiver_mix: false,
    };
    let streams = vec![stream(0x1b, 0x100), stream(3, audio)];
    Pmt { pcr: 0x100, video: Some((0x100, VideoCodec::H264)), audio: vec![track], streams, ..Pmt::default() }
}

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    near.set_read_timeout(Some(LONG)).unwrap();
    (near, listener.accept().unwrap().0)
}

#[test]
fn one_reading_for_several_clients() {
    let (fast, slow) = (pair(), pair());
    let clients = Arc::new(Clients::default());
    clients.lock().extend([fast.1, slow.1].map(|client| Client::new(client).unwrap()));
    let pids = Arc::new(Mutex::new(Vec::new()));
    let (changed, changes) = mpsc::channel();
    let (sender, empty) = mpsc::channel();
    let gone = move || _ = sender.send(());
    let source = Box::new(Endless(pids.clone()));
    let sending = Sending::start(source, &pmt(0x101), changes, clients.clone(), gone).unwrap();

    // much more than fits between them while the slow one does not read
    let read = |mut client: &TcpStream, length: usize| {
        let mut data = vec![0; HEAD.len() + length * PACKET];
        client.read_exact(&mut data).unwrap();
        assert!(data.starts_with(HEAD.as_bytes()));
        data.split_off(HEAD.len())
    };
    let check = |data: &[u8]| {
        let packets = data.as_chunks::<PACKET>().0;
        assert!(packets.iter().all(|packet| packet[0] == 0x47));
        // the tables come first and again, counted on
        assert_eq!((packets[0][1] & 0x1f, packets[0][2]), (0, 0));
        packets.iter().filter(|packet| (packet[1] & 0x1f, packet[2]) == (0, 0)).map(|packet| packet[3] & 0xf).collect()
    };
    let counted: Vec<u8> = check(&read(&fast.0, 200_000));
    assert!(counted.iter().zip(0..).all(|(count, n)| *count == n % 16), "{counted:?}");
    let _: Vec<u8> = check(&read(&slow.0, 60_000));

    changed.send(pmt(0x102)).unwrap();
    let begun = Instant::now();
    while pids.lock().unwrap().len() < 2 && begun.elapsed() < LONG {
        let _ = (&fast.0).read(&mut [0; 4096]);
    }
    assert_eq!(*pids.lock().unwrap(), [vec![0x100, 0x101], vec![0x100, 0x102]]);
    drop(fast.0);
    assert_eq!(empty.recv_timeout(Duration::from_millis(300)), Err(RecvTimeoutError::Timeout));
    drop(slow.0);
    assert_eq!(empty.recv_timeout(LONG), Ok(()));
    drop(sending);
}

#[test]
fn clients_that_wait_for_a_tuner() {
    let mut streams = Streams::default();
    let (mut first, far) = pair();
    let channel = ChannelId(1);
    let far = streams.join(channel, far).unwrap();
    streams.begin(channel, 5, far);
    let (mut second, far) = pair();
    assert!(streams.join(channel, far).is_none() && streams.is_on());
    assert!(streams.is_wanted(channel, 5) && !streams.is_wanted(channel, 4));
    assert_eq!((streams.end(channel), streams.end(channel)), (Some(5), None));
    for client in [&mut first, &mut second] {
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 503 "));
    }
    assert!(!streams.is_on());
}
