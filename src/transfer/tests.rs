use super::*;

fn db() -> Connection {
    let mut c = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut c).unwrap();
    c
}
fn load(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("tests/import/{name}.json")).unwrap()).unwrap()
}
/// Imports everything, and gives back the preview and the monitors by name.
fn run(c: &Connection, v: &Value) -> (Plan, HashMap<String, Monitor>) {
    let mut f = formats::read(v).unwrap();
    let p = plan(c, &mut f).unwrap();
    apply(c, f, &p, None, false).unwrap();
    (p, Monitor::load_all(c).unwrap().into_iter().map(|m| (m.name.clone(), m)).collect())
}
fn of<'a>(p: &'a Plan, name: &str) -> &'a Row {
    p.monitors.iter().chain(&p.channels).find(|r| r.name == name).unwrap()
}

#[test]
fn uptime_kuma_backup() {
    let c = db();
    let (p, m) = run(&c, &load("uptime-kuma"));
    assert!(p.monitors.iter().all(|r| r.name != "Shop"), "groups are not monitors");
    let api = &m["Checkout API"];
    assert_eq!((api.group_name.as_str(), api.interval_s, api.timeout_s, api.retries), ("Production / Shop", 30, 24, 0));
    assert_eq!(
        api.config,
        json!({ "method": "POST", "expected_status": "200-299,404", "headers": "X-Env: production", "body": "{\"ping\": true}",
                "follow_redirects": false, "ignore_tls": true, "auth_user": "probe", "auth_pass": "example" })
    );
    assert_eq!(api.channel_ids.len(), 2, "Slack and the webhook, but not Signal");
    assert_eq!(m["Website"].retries, 3);
    assert_eq!(m["Search works"].channel_ids.len(), 0, "sent nothing there, so it sends nothing here");
    assert_eq!(m["No error on the page"].config["keyword_invert"], true);
    assert_eq!(m["Database port"].target, "db.example.com:5432");
    assert!(m["Gateway"].paused && !m["Website"].paused);
    assert_eq!((&m["Mail records"].config["record_type"], &m["Mail records"].config["resolver"]), (&json!("MX"), &json!("8.8.8.8")));
    assert_eq!(m["Nightly backup"].push_token.as_deref(), Some("aB3dE6gH9k"), "the job keeps its address");
    for gone in ["Cache", "Old site stays off", "Signal"] {
        assert_eq!((of(&p, gone).action, of(&p, gone).notes.len()), (Action::Unsupported, 1), "{gone}");
        assert!(!m.contains_key(gone));
    }
    assert_eq!(m["Stock level"].kind, "json");
    assert!(m["Stock level"].config["json_path"].is_string() && m["Stock level"].config["json_value"].is_string());
    assert!(of(&p, "Behind the proxy").notes[0].contains("proxy"));
    let ch: Vec<Channel> = c.prepare(&format!("SELECT {CHANNEL_COLS} FROM channels ORDER BY id")).unwrap().query_map([], Channel::from_row).unwrap().map(Result::unwrap).collect();
    assert_eq!(ch.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(), ["slack", "email", "webhook", "ntfy"]);
    assert_eq!((&ch[0].config["mention"], ch[0].is_default), (&json!("<!channel>"), true));
    assert_eq!(ch[1].config["to"], "oncall@example.com, lead@example.com");
    assert_eq!(ch[2].config["headers"], "X-Api-Key: example");
    assert!(!ch[3].enabled);

    // Again: nothing new.
    let (p, again) = run(&c, &load("uptime-kuma"));
    assert_eq!(again.len(), m.len());
    assert!(p.monitors.iter().chain(&p.channels).all(|r| r.action != Action::Add));
}

/// Version 2 of Uptime Kuma has no backup, so docs/import-export.md reads its database, where the names differ.
#[test]
fn uptime_kuma_database() {
    let v = json!({
        "monitorList": [
            { "id": 1, "name": "Production", "type": "group", "active": 0 },
            { "id": 2, "name": "API", "type": "http", "active": 1, "parent": 1, "url": "https://api.example.com", "interval": 20, "timeout": 0, "maxretries": 0,
              "accepted_statuscodes_json": "[\"200-299\"]", "maxredirects": 10, "ignore_tls": 1, "upside_down": 0, "auth_method": "bearer", "method": "GET" },
            { "id": 3, "name": "Job", "type": "push", "active": 1, "push_token": "0123456789abcdef0123456789abcdef", "interval": 60, "maxretries": 0 },
        ],
        "notificationList": [{ "id": 7, "name": "Chat", "active": 1, "is_default": 0, "config": "{\"type\":\"discord\",\"discordWebhookUrl\":\"https://discord.com/api/webhooks/1/x\"}" }],
        "monitorNotification": [{ "monitor_id": 2, "notification_id": 7 }],
    });
    let (p, m) = run(&db(), &v);
    let api = &m["API"];
    assert!(api.paused, "its group is paused");
    assert_eq!((api.timeout_s, api.channel_ids.len(), &api.config["ignore_tls"]), (16, 1, &json!(true)));
    assert!(of(&p, "API").notes[0].contains("bearer token"));
    assert_eq!(m["Job"].push_token.as_deref().map(str::len), Some(32));
}

#[test]
fn uptimerobot() {
    let c = db();
    c.execute("INSERT INTO channels(id,name,kind,config,is_default,created_at) VALUES(1,'Chat','slack','{}',1,0)", []).unwrap();
    let (_, m) = run(&c, &load("uptimerobot-v2"));
    assert_eq!((m["Website"].config["method"].as_str(), m["Website"].channel_ids.as_slice()), (Some("HEAD"), &[1][..]), "gets the default channels");
    assert_eq!((&m["No error"].config["keyword_invert"], &m["No error"].config["keyword_case_insensitive"], &m["No error"].config["method"]), (&json!(true), &json!(true), &json!("GET")));
    assert!(m["Search works"].config["keyword_invert"].is_null());
    assert!(m["Gateway"].paused);
    assert_eq!(m["Mail"].target, "mail.example.com:25");
    assert!(m["Backup"].push_token.is_some());

    let v3 = load("uptimerobot-v3");
    assert_eq!(formats::read(&v3).unwrap().notes.len(), 1, "says that there are more parts");
    let (p, m) = run(&db(), &v3);
    assert_eq!(m["API"].config, json!({ "method": "POST", "expected_status": "2xx,404", "headers": "X-Env: production\nAuthorization: Bearer example", "body": "{\"ping\":true}", "follow_redirects": false }));
    assert!(m["Database"].paused && m["Database"].target == "db.example.com:5432");
    assert_eq!(of(&p, "Names").action, Action::Unsupported);
}

#[test]
fn better_stack() {
    let (p, m) = run(&db(), &load("better-stack"));
    assert_eq!((&m["Homepage"].config["headers"], &m["Homepage"].config["auth_user"]), (&json!("X-Env: production"), &json!("probe")));
    assert!(of(&p, "Homepage").notes[0].contains("password"));
    assert_eq!((&m["Login"].config["expected_status"], &m["Login"].config["ignore_tls"]), (&json!("200,401"), &json!(true)));
    assert_eq!(m["No error"].config["keyword_invert"], true);
    assert_eq!((m["Mail"].target.as_str(), m["Mail"].timeout_s), ("mail.example.com:587", 5));
    assert!(m["Gateway"].paused && m["Gateway"].timeout_s == 1);
    assert_eq!(of(&p, "Sign in").action, Action::Unsupported);
}

#[test]
fn list_by_hand_and_other_files() {
    let (p, m) = run(&db(), &load("list"));
    let api = &m["api.example.com"];
    assert_eq!((api.target.as_str(), api.group_name.as_str(), api.interval_s), ("https://api.example.com/health", "Production", 30));
    assert_eq!((m["Database"].kind.as_str(), m["Backup"].kind.as_str()), ("tcp", "push"));
    assert_eq!(of(&p, "Broken").action, Action::Unsupported);
    for bad in [json!({}), json!([]), json!("x"), json!(null), json!({ "monitors": 3 }), json!({ "format": "nadi", "version": 99, "monitors": [{}] }), json!({ "monitorList": [1, null] })] {
        if let Ok(mut f) = formats::read(&bad) {
            assert!(plan(&db(), &mut f).unwrap().monitors.iter().all(|r| r.action == Action::Unsupported), "{bad}");
        }
    }
}

#[test]
fn nadi_round_trip() {
    let c = db();
    run(&c, &load("uptime-kuma"));
    let ids: HashMap<String, i64> = Monitor::load_all(&c).unwrap().into_iter().map(|m| (m.name, m.id)).collect();
    c.execute("INSERT INTO status_pages(slug,title,brand,created_at) VALUES('acme','Acme','{\"accent\":\"#7c3aed\",\"logo\":\"x.svg\"}',0)", []).unwrap();
    crate::api::pages::save_monitors(&c, 1, &[PageMonitor { monitor_id: ids["Website"], section: "Web".into() }, PageMonitor { monitor_id: ids["Checkout API"], section: String::new() }]).unwrap();
    let file = export_json(&c, true).unwrap();

    // Into an empty nadi, where the ids are different.
    let other = db();
    other.execute("INSERT INTO monitors(id,name,kind,target,created_at,updated_at) VALUES(40,'Mine','ping','10.9.9.9',0,0)", []).unwrap();
    run(&other, &file);
    let mut back = export_json(&other, true).unwrap();
    back["monitors"].as_array_mut().unwrap().retain(|m| m["name"] != "Mine");
    // The same apart from the ids, which only link things inside one file.
    let shape = |f: &Value| {
        let names: HashMap<String, String> = ["monitors", "channels"].iter().flat_map(|k| f[k].as_array().unwrap().iter().map(move |x| (format!("{k}{}", x["id"]), x["name"].to_string()))).collect();
        let mut f = f.clone();
        for m in f["monitors"].as_array_mut().unwrap() {
            let mut to: Vec<_> = m["channel_ids"].as_array().unwrap().iter().map(|i| names[&format!("channels{i}")].clone()).collect();
            to.sort();
            m["channel_ids"] = json!(to);
            m["id"] = Value::Null;
        }
        f["channels"].as_array_mut().unwrap().iter_mut().for_each(|x| x["id"] = Value::Null);
        for m in f["pages"][0]["monitors"].as_array_mut().unwrap() {
            m["monitor_id"] = names[&format!("monitors{}", m["monitor_id"])].clone().into();
        }
        f["exported_at"] = Value::Null;
        f
    };
    assert_eq!(shape(&file), shape(&back));

    let open = export_json(&c, false).unwrap().to_string();
    for secret in ["\"example\"", "hooks.slack.com", "aB3dE6gH9k", "X-Env", "probe"] {
        assert!(!open.contains(secret), "{secret} is in a file without secrets");
    }
}

#[test]
fn only_the_chosen_rows() {
    let c = db();
    let mut f = formats::read(&load("uptime-kuma")).unwrap();
    let p = plan(&c, &mut f).unwrap();
    let at = p.monitors.iter().position(|r| r.name == "Website").unwrap();
    // Choosing something that can't be imported changes nothing.
    let cache = p.monitors.iter().position(|r| r.name == "Cache").unwrap();
    let only = Only { monitors: [at, cache, 999].into(), channels: [0].into(), pages: HashSet::new() };
    let done = apply(&c, f, &p, Some(&only), true).unwrap();
    let all = Monitor::load_all(&c).unwrap();
    assert_eq!((done.monitors.len(), done.channels, all.len()), (1, 1, 1));
    assert!(all[0].paused && all[0].channel_ids.len() == 1, "paused as asked, without the channel that was left out");
}
