use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};

use vnotch_core::agents::http::{parse_head, read_body, read_head, response};

use super::*;

type Requests = thread::JoinHandle<Vec<(String, Vec<u8>)>>;

/// A plain-HTTP phone on loopback: answers each request with the next of `answers`; yields `(path, body)` of each.
fn receiver(answers: Vec<(u16, &'static str)>) -> (Phone, Requests) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let worker = thread::spawn(move || {
        answers
            .into_iter()
            .map(|(code, body)| {
                let (mut stream, _) = listener.accept().expect("accept");
                let (head, mut rest) = read_head(&mut stream).expect("head");
                let head = parse_head(&head).expect("parse");
                read_body(&mut stream, &mut rest, head.content_length).expect("body");
                stream.write_all(&response(code, body)).expect("answer");
                (head.path, rest)
            })
            .collect()
    });
    let phone = Phone {
        id: 1,
        alias: "Pixel".to_owned(),
        ip: Ipv4Addr::LOCALHOST,
        port,
        https: false,
        kind: crate::localsend::DeviceKind::Mobile,
        model: None,
    };
    (phone, worker)
}

fn events_of(target: &Phone, items: Vec<Item>, pin: Option<&str>) -> Vec<Event> {
    let (tx, rx) = mpsc::channel();
    let order = Order {
        target: target.clone(),
        items,
        me: DeviceInfo::default(),
        pin: pin.map(str::to_owned),
    };
    run(&order, &Arc::default(), &tx);
    rx.try_iter().collect()
}

#[test]
fn a_file_is_prepared_then_uploaded_with_its_token() {
    let bytes = b"0123456789";
    let path = std::env::temp_dir().join(format!("vnotch-ls-send-{}.bin", std::process::id()));
    std::fs::write(&path, bytes).expect("write");
    let (phone, worker) = receiver(vec![
        (200, r#"{"sessionId":"s","files":{"0":"t"}}"#),
        (200, "{}"),
    ]);
    let item = Item::File {
        path: path.clone(),
        name: "photo.jpg".to_owned(),
        size: 10,
    };
    let events = events_of(&phone, vec![item], None);
    let requests = worker.join().expect("receiver");
    let _ = std::fs::remove_file(&path);
    assert_eq!(requests[0].0, "/api/localsend/v2/prepare-upload");
    let prepare: serde_json::Value = serde_json::from_slice(&requests[0].1).expect("json");
    assert_eq!(prepare["files"]["0"]["fileName"], "photo.jpg");
    assert_eq!(prepare["files"]["0"]["fileType"], "image/jpeg");
    assert!(prepare["files"]["0"].get("preview").is_none());
    assert_eq!(
        requests[1].0,
        "/api/localsend/v2/upload?sessionId=s&fileId=0&token=t"
    );
    assert_eq!(requests[1].1, bytes);
    assert_eq!(
        events[events.len() - 2..],
        [Event::Progress(100), Event::Done]
    );
}

#[test]
fn a_declined_send_reports_rejected() {
    let (phone, worker) = receiver(vec![(403, "{}")]);
    let events = events_of(&phone, vec![Item::Text("oi".to_owned())], None);
    worker.join().expect("receiver");
    assert_eq!(events, [Event::Failed("clipboard.sendRejected")]);
}

#[test]
fn a_text_message_goes_as_a_preview() {
    let (phone, worker) = receiver(vec![(204, "")]);
    let events = events_of(&phone, vec![Item::Text("oi".to_owned())], None);
    let requests = worker.join().expect("receiver");
    let prepare: serde_json::Value = serde_json::from_slice(&requests[0].1).expect("json");
    assert_eq!(prepare["files"]["0"]["preview"], "oi");
    assert_eq!(prepare["files"]["0"]["fileType"], "text/plain");
    assert_eq!(events, [Event::Done]);
}

#[test]
fn long_text_goes_as_a_file_without_a_preview() {
    let long = Item::Text("x".repeat(MESSAGE_MAX + 1));
    assert_eq!(file_dto("0".to_owned(), &long, 1).preview, None);
    let short = Item::Text("x".repeat(MESSAGE_MAX));
    assert!(file_dto("0".to_owned(), &short, 1).preview.is_some());
    assert_eq!(
        file_dto("0".to_owned(), &short, 2).preview,
        None,
        "only a lone text is a message"
    );
}

#[test]
fn a_pin_request_asks_and_the_pin_goes_in_the_query() {
    let (phone, worker) = receiver(vec![(401, "{}")]);
    assert_eq!(
        events_of(&phone, vec![Item::Text("oi".to_owned())], None),
        [Event::PinNeeded]
    );
    worker.join().expect("receiver");
    let (phone, worker) = receiver(vec![(204, "")]);
    assert_eq!(
        events_of(&phone, vec![Item::Text("oi".to_owned())], Some("12 34")),
        [Event::Done]
    );
    assert_eq!(
        worker.join().expect("receiver")[0].0,
        "/api/localsend/v2/prepare-upload?pin=12+34"
    );
    let (phone, worker) = receiver(vec![(429, "{}")]);
    assert_eq!(
        events_of(&phone, vec![Item::Text("oi".to_owned())], Some("1")),
        [Event::Failed("localsend.pinLocked")]
    );
    worker.join().expect("receiver");
}
