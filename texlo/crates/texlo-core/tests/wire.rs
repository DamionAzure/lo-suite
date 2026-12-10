use texlo_core::protocol::*;
use texlo_core::reg::{Codec, KeyInfo, PluginUsage, Usage};
use texlo_core::wire::*;

fn split(frame: &[u8]) -> (Header, Vec<u8>) {
    let h = Header::decode(frame[..HEADER_LEN].try_into().unwrap()).unwrap();
    (h, frame[HEADER_LEN..].to_vec())
}

#[test]
fn header_is_exactly_64_bytes_with_magic() {
    let f = encode_client(&ClientMsg::Hello { name: "x".into() }).unwrap();
    assert_eq!(HEADER_LEN, 64);
    assert_eq!(&f[..4], b"TXLO");
    assert_eq!(f.len(), 64 + 1);
}

#[test]
fn every_client_message_round_trips() {
    let msgs = vec![
        ClientMsg::Hello { name: "inst-a".into() },
        ClientMsg::Get { key: "k/a".into(), req: 7 },
        ClientMsg::Set { key: "k/a".into(), value: Payload::raw(vec![0, 255, 1]), expected_rev: Some(0), req: 8 },
        ClientMsg::Set { key: "k/b".into(), value: Payload::utf8("héllo"), expected_rev: None, req: 0 },
        ClientMsg::Subscribe { prefix: "k/".into() },
        ClientMsg::List { prefix: "x/notes/".into(), req: 11 },
        ClientMsg::Delete { key: "x/notes/alias/web".into(), recursive: false, req: 12 },
        ClientMsg::Delete { key: "x/notes/".into(), recursive: true, req: 13 },
        ClientMsg::Usage { req: 14 },
    ];
    for m in msgs {
        let (h, body) = split(&encode_client(&m).unwrap());
        // compare via the JSON view (Payload/messages have no PartialEq on purpose)
        assert_eq!(
            serde_json::to_string(&decode_client(&h, &body).unwrap()).unwrap(),
            serde_json::to_string(&m).unwrap()
        );
    }
}

#[test]
fn every_server_message_round_trips() {
    let msgs = vec![
        ServerMsg::Welcome { instance_id: 9 },
        ServerMsg::Value { key: "k".into(), value: Some(Payload::json(&serde_json::json!({"a":1}))), rev: 3, req: 4 },
        ServerMsg::Value { key: "k".into(), value: None, rev: 0, req: 5 },
        ServerMsg::Changed { key: "k".into(), value: Payload::raw(vec![1, 2, 3]), rev: 2, by: 6 },
        ServerMsg::Conflict { key: "k".into(), current_rev: 12, req: 1 },
        ServerMsg::Error { message: "boom".into(), req: 2 },
        ServerMsg::Listing { entries: vec![], req: 3 },
        ServerMsg::Listing {
            entries: vec![
                KeyInfo { key: "x/notes/alias/web".into(), size: 92, codec: Codec::Json, rev: 3, saved: true },
                KeyInfo { key: "x/notes/live/info".into(), size: 0, codec: Codec::Raw, rev: 1, saved: false },
                KeyInfo { key: "x/é/😀".into(), size: u64::MAX, codec: Codec::Utf8, rev: u64::MAX, saved: true },
            ],
            req: 4,
        },
        ServerMsg::Deleted { count: 0, req: 5 },
        ServerMsg::Deleted { count: 12345, req: 6 },
        ServerMsg::UsageReport { usage: Usage::default(), req: 7 },
        ServerMsg::UsageReport {
            usage: Usage {
                folder: Some("/home/me/texlo-data".into()),
                disk_is_estimate: true,
                plugins: vec![
                    PluginUsage { name: "networkspace".into(), keys: 3, bytes: 57, disk: 12288 },
                    PluginUsage { name: "é😀".into(), keys: u64::MAX, bytes: u64::MAX, disk: u64::MAX },
                ],
                other_files: 2,
                other_bytes: 9,
                other_disk: 8192,
            },
            req: 8,
        },
    ];
    for m in msgs {
        let (h, body) = split(&encode_server(&m).unwrap());
        assert_eq!(
            serde_json::to_string(&decode_server(&h, &body).unwrap()).unwrap(),
            serde_json::to_string(&m).unwrap()
        );
    }
}

#[test]
fn bad_frames_are_rejected() {
    let good = encode_client(&ClientMsg::Hello { name: "x".into() }).unwrap();
    let hdr = |f: &[u8]| -> [u8; HEADER_LEN] { f[..HEADER_LEN].try_into().unwrap() };

    let mut bad_magic = hdr(&good);
    bad_magic[0] = b'X';
    assert!(matches!(Header::decode(&bad_magic), Err(WireError::BadMagic)));

    let mut bad_ver = hdr(&good);
    bad_ver[4] = 99;
    assert!(matches!(Header::decode(&bad_ver), Err(WireError::BadVersion(99))));

    let mut huge = hdr(&good);
    huge[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(Header::decode(&huge), Err(WireError::TooLarge)));

    // unknown codec on a Set
    let mut set = encode_client(&ClientMsg::Set {
        key: "k".into(), value: Payload { codec: Codec::Raw, bytes: vec![1] }, expected_rev: None, req: 0,
    }).unwrap();
    set[40] = 200;
    let (h, body) = split(&set);
    assert!(matches!(decode_client(&h, &body), Err(WireError::BadCodec(200))));

    // body shorter than the header promises
    let (h, body) = split(&good);
    assert!(decode_client(&h, &body[..0]).is_err());
}

#[test]
fn json_view_is_readable() {
    let m = ServerMsg::Changed { key: "demo/n".into(), value: Payload::json(&serde_json::json!(5)), rev: 2, by: 1 };
    let v = serde_json::to_string(&m).unwrap();
    assert_eq!(v, r#"{"t":"changed","key":"demo/n","value":{"codec":"json","data":5},"rev":2,"by":1}"#);
    let raw = serde_json::to_string(&Payload::raw(vec![0xde, 0xad])).unwrap();
    assert!(raw.contains("2 bytes: dead"));
}

#[test]
fn damaged_listings_are_refused_never_misread() {
    let good = ServerMsg::Listing {
        entries: vec![KeyInfo { key: "x/p/a".into(), size: 5, codec: Codec::Raw, rev: 1, saved: true }],
        req: 1,
    };
    let frame = encode_server(&good).unwrap();
    let (h, body) = split(&frame);
    assert!(decode_server(&h, &body).is_ok());

    // every truncation of the payload is an error (the header's length is patched to match)
    for cut in 0..body.len() {
        let mut h2 = h;
        h2.value_len = cut as u32;
        assert!(decode_server(&h2, &body[..cut]).is_err(), "cut at {cut} was accepted");
    }
    // trailing garbage
    let mut longer = body.clone();
    longer.push(0);
    let mut h2 = h;
    h2.value_len += 1;
    assert!(decode_server(&h2, &longer).is_err());
    // an absurd entry count cannot allocate gigabytes: it is refused up front
    let mut huge = body.clone();
    huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_server(&h, &huge).is_err());
    // an unknown codec byte
    let mut bad_codec = body.clone();
    let n = bad_codec.len();
    bad_codec[n - 2] = 200;
    assert!(matches!(decode_server(&h, &bad_codec), Err(WireError::BadCodec(200))));
}

#[test]
fn the_new_messages_have_a_readable_json_view() {
    let m = ServerMsg::Listing {
        entries: vec![KeyInfo { key: "x/p/a".into(), size: 5, codec: Codec::Json, rev: 2, saved: true }],
        req: 9,
    };
    assert_eq!(
        serde_json::to_string(&m).unwrap(),
        r#"{"t":"listing","entries":[{"key":"x/p/a","size":5,"codec":"json","rev":2,"saved":true}],"req":9}"#
    );
    let d = ClientMsg::Delete { key: "x/p/".into(), recursive: true, req: 3 };
    assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"t":"delete","key":"x/p/","recursive":true,"req":3}"#);
}

#[test]
fn damaged_usage_reports_are_refused_never_misread() {
    let good = ServerMsg::UsageReport {
        usage: Usage {
            folder: Some("/d".into()),
            disk_is_estimate: false,
            plugins: vec![PluginUsage { name: "p".into(), keys: 1, bytes: 14, disk: 4096 }],
            other_files: 1,
            other_bytes: 2,
            other_disk: 3,
        },
        req: 1,
    };
    let frame = encode_server(&good).unwrap();
    let (h, body) = split(&frame);
    assert!(decode_server(&h, &body).is_ok());
    for cut in 0..body.len() {
        let mut h2 = h;
        h2.value_len = cut as u32;
        assert!(decode_server(&h2, &body[..cut]).is_err(), "cut at {cut} was accepted");
    }
    let mut longer = body.clone();
    longer.push(0);
    let mut h2 = h;
    h2.value_len += 1;
    assert!(decode_server(&h2, &longer).is_err());
    // an absurd plugin count must not allocate: the count sits just before the entries
    let count_at = body.len() - (4 + 1 + 24) - 4;
    let mut huge = body.clone();
    huge[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_server(&h, &huge).is_err());
}
