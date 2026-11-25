//! Tailscale from `tailscale status --json` (on the worker, every 60 s and
//! only while the network panel is visible): this computer and the other
//! computers of the same user, online first.
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peer {
    pub name: String,
    pub os: String,
    pub ip: String,
    pub online: bool,
    pub last_seen: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub running: bool,
    pub state: String,
    pub me: Peer,
    pub peers: Vec<Peer>,
}

fn peer(v: &Value) -> Peer {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut name = s("HostName");
    if name.is_empty() || name == "localhost" {
        name = s("DNSName").split('.').next().unwrap_or("").to_string();
    }
    Peer {
        name,
        os: s("OS"),
        ip: v
            .get("TailscaleIPs")
            .and_then(Value::as_array)
            .and_then(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .find(|ip| !ip.contains(':'))
            })
            .unwrap_or("")
            .to_string(),
        online: v.get("Online").and_then(Value::as_bool).unwrap_or(false),
        last_seen: s("LastSeen"),
    }
}

pub fn parse(json: &str) -> Option<Status> {
    let v: Value = serde_json::from_str(json).ok()?;
    let state = v
        .get("BackendState")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let me_v = v.get("Self")?;
    let mut me = peer(me_v);
    me.online = state == "Running";
    let uid = me_v.get("UserID").and_then(Value::as_i64);
    let mut peers: Vec<Peer> = v
        .get("Peer")
        .and_then(Value::as_object)
        .map(|m| {
            m.values()
                .filter(|p| uid.is_none() || p.get("UserID").and_then(Value::as_i64) == uid)
                .filter(|p| {
                    !p.get("ShareeNode")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
                .map(peer)
                .collect()
        })
        .unwrap_or_default();
    peers.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
    Some(Status {
        running: state == "Running",
        state,
        me,
        peers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const JSON: &str = r#"{
  "Version": "1.76.6",
  "BackendState": "Running",
  "Self": {"ID": "n1", "HostName": "mainframe", "DNSName": "mainframe.tail1234.ts.net.",
           "OS": "linux", "UserID": 42, "TailscaleIPs": ["100.64.0.1", "fd7a:115c::1"], "Online": true},
  "Peer": {
    "nodekey:a": {"HostName": "workstation", "OS": "linux", "UserID": 42,
                  "TailscaleIPs": ["100.64.0.2"], "Online": true, "LastSeen": "0001-01-01T00:00:00Z"},
    "nodekey:b": {"HostName": "laptop", "OS": "linux", "UserID": 42,
                  "TailscaleIPs": ["100.64.0.3"], "Online": false, "LastSeen": "2026-11-23T10:00:00Z"},
    "nodekey:c": {"HostName": "friends-nas", "OS": "linux", "UserID": 7,
                  "TailscaleIPs": ["100.64.0.9"], "Online": true},
    "nodekey:d": {"HostName": "localhost", "DNSName": "phone.tail1234.ts.net.", "OS": "android",
                  "UserID": 42, "TailscaleIPs": ["100.64.0.4"], "Online": true}
  }
}"#;

    #[test]
    fn own_computers_online_first() {
        let s = parse(JSON).unwrap();
        assert!(s.running);
        assert_eq!(s.me.name, "mainframe");
        assert_eq!(s.me.ip, "100.64.0.1");
        let names: Vec<&str> = s.peers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["phone", "workstation", "laptop"]);
        assert!(!s.peers[2].online);
        let stopped = parse(r#"{"BackendState":"Stopped","Self":{"HostName":"x"}}"#).unwrap();
        assert!(!stopped.running);
        assert!(parse("not json").is_none());
    }
}
