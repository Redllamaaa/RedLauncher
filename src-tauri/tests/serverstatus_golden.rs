use redlauncher_lib::serverstatus::get_status;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn matches_node_serverstatus() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/serverstatus_golden.json")).unwrap();
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let got = match c["hex"].as_str() {
            Some(h) => {
                let payload = hex(h);
                let l = TcpListener::bind("127.0.0.1:0").unwrap();
                let port = l.local_addr().unwrap().port();
                let t = std::thread::spawn(move || {
                    let (mut s, _) = l.accept().unwrap();
                    let mut b = [0u8; 2];
                    s.read_exact(&mut b).unwrap();
                    assert_eq!(b, [0xfe, 0x01]);
                    s.write_all(&payload).unwrap();
                });
                let r = get_status("127.0.0.1", Some(port));
                t.join().unwrap();
                r
            }
            None => get_status("127.0.0.1", Some(1)),
        };
        let want = &c["res"];
        match (got, want.get("ok"), want.get("err")) {
            (Ok(s), Some(ok), _) => assert_eq!(&serde_json::to_value(&s).unwrap(), ok, "{name}"),
            (Err(e), _, Some(err)) => assert_eq!(e, err.as_str().unwrap(), "{name}"),
            (g, _, _) => panic!("{name}: got {g:?}, want {want}"),
        }
    }
}
