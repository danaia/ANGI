use super::{journal::Journal, *};

fn now() -> Settings {
    serde_json::from_str(
        r#"{"theme":"dark","night-light":false,"night-warmth":40,"volume":30,"mouse-speed":0,"mouse-scroll":100,
            "mouse-natural":false,"mouse-left":false}"#,
    )
    .unwrap()
}

fn call(name: &str, arguments: Value) -> Call {
    Call { name: name.into(), arguments: arguments.to_string() }
}

#[test]
fn a_color_request_becomes_one_change_and_can_be_undone_in_any_state() {
    let first = plan(&[call("set_color", json!({"place": "memory_and_storage", "color": "blue"}))], &now());
    assert_eq!(first.done, ["Changed the Memory and storage panel to blue."]);
    assert_eq!(first.changes.keys().collect::<Vec<_>>(), ["color/memory_and_storage"]);
    let mut journal = Journal::default();
    let one = journal.add("blue", &now(), first.changes.clone());
    let mut state = now();
    state.extend(first.changes);

    let second = plan(&[call("set_color", json!({"place": "memory_and_storage", "color": "green"}))], &state);
    let two = journal.add("green", &state, second.changes.clone());
    let blue = state["color/memory_and_storage"].clone();
    state.extend(second.changes);

    // The older change is covered by the newer one: nothing happens, and it can still be undone later.
    assert_eq!(journal.undo(&[one], &state), (Settings::new(), 1));
    assert_eq!(journal.last().unwrap().id, two);
    let (restore, kept) = journal.undo(&[two], &state);
    assert_eq!((&restore["color/memory_and_storage"], kept), (&blue, 0));
    state.extend(restore);
    let (restore, _) = journal.undo(&[one], &state);
    assert_eq!(restore["color/memory_and_storage"], Value::Null);
    assert!(journal.last().is_none());
}

#[test]
fn undoing_everything_returns_to_the_start_but_keeps_what_the_person_changed_since() {
    let (mut journal, mut state) = (Journal::default(), now());
    for theme in ["light", "dark", "light"] {
        let changes = plan(&[call("set_theme", json!({"theme": theme})), call("set_volume", json!({"percent": theme.len() * 10}))], &state).changes;
        journal.add(theme, &state, changes.clone());
        state.extend(changes);
    }
    state.insert("mouse-speed".into(), 20.into());
    let ids: Vec<i32> = journal.changes.iter().map(|change| change.id).collect();
    let (restore, kept) = journal.undo(&ids, &state);
    assert_eq!(kept, 0);
    state.extend(restore);
    assert_eq!((&state["theme"], &state["volume"], &state["mouse-speed"]), (&json!("dark"), &json!(30), &json!(20)));

    let id = journal.add("light", &state, plan(&[call("set_theme", json!({"theme": "light"}))], &state).changes);
    // Still dark: the person already switched back in Settings.
    assert_eq!(journal.undo(&[id], &state), (Settings::new(), 1));
    assert!(journal.last().is_none(), "it does not block older changes");
}

#[test]
fn unsafe_or_unknown_calls_change_nothing() {
    for bad in [
        call("set_color", json!({"place": "terminal", "color": "blue"})),
        call("set_color", json!({"place": "../etc", "color": "blue"})),
        call("set_color", json!({"place": "network", "color": "wibble"})),
        call("set_color", json!({"place": "network", "color": "white"})),
        call("set_volume", json!({"percent": 400})),
        call("set_mouse", json!({})),
        call("set_mouse", json!({"scroll_speed": 1})),
        call("run_command", json!({"command": "reboot"})),
        call("not_possible", json!({"kind": "change"})),
        call("show_or_hide", json!({"item": "close_button", "visible": false})),
        Call { name: "set_theme".into(), arguments: "{\"theme\": \"li".into() },
    ] {
        let plan = plan(std::slice::from_ref(&bad), &now());
        assert!(plan.changes.is_empty() && plan.done.is_empty() && plan.refused.len() == 1, "{bad:?} {plan:?}");
    }
    let mut silent = now();
    silent.remove("volume");
    assert_eq!(plan(&[call("set_volume", json!({"percent": 10}))], &silent).refused.len(), 1);
}

#[test]
fn several_changes_share_one_undo_and_repeats_are_noticed() {
    let calls = [
        call("set_theme", json!({"theme": "light"})),
        call("set_color", json!({"place": "top_bar", "color": "white"})),
        call("set_night_light", json!({"on": false})),
    ];
    let plan = plan(&calls, &now());
    // White is allowed because the first change makes the theme light.
    assert_eq!(plan.changes.keys().collect::<Vec<_>>(), ["color/top_bar", "theme"]);
    assert!(plan.done[2].ends_with("It already was."), "{:?}", plan.done);
}

#[test]
fn the_logo_can_be_hidden_and_shown_and_other_requests_are_offered_to_agent_angi() {
    let hide = plan(&[call("show_or_hide", json!({"item": "angi_logo", "visible": false}))], &now());
    assert_eq!((hide.done[0].as_str(), hide.handoff), ("Hid the ANGI logo on the ANGI panel.", false));
    assert_eq!(hide.changes["hidden/angi_logo"], true);
    let mut state = now();
    state.extend(hide.changes);
    let show = plan(&[call("show_or_hide", json!({"item": "angi_logo", "visible": true}))], &state);
    assert_eq!(show.changes["hidden/angi_logo"], Value::Null);

    assert!(plan(&[call("not_possible", json!({"kind": "change"}))], &now()).handoff);
    assert!(!plan(&[call("not_possible", json!({"kind": "question"}))], &now()).handoff);
    assert!(plan(&[call("set_color", json!({"place": "terminal", "color": "blue"}))], &now()).handoff);
    assert!(plan(&[call("show_or_hide", json!({"item": "network", "visible": false}))], &now()).handoff);
}

#[test]
fn guesses_the_request_does_not_support_are_stopped() {
    let mut undo = [call("undo", json!({"which": "all"}))];
    check("go back to how it was", &mut undo).unwrap();
    assert_eq!(undo[0].arguments, r#"{"which":"last"}"#);
    let mut all = [call("undo", json!({"which": "all"}))];
    check("undo all of it", &mut all).unwrap();
    assert!(all[0].arguments.contains("all"));

    let mut many = ["set_theme", "set_volume", "set_mouse"].map(|name| call(name, json!({})));
    assert!(check("update the system", &mut many).is_err());
    assert!(check("dark theme, volume 20 and a faster mouse", &mut many).is_ok());
    let mut date = [call("show_or_hide", json!({"item": "date", "visible": false}))];
    assert!(check("hello", &mut date).is_err());
    assert!(check("I don't want to see the date", &mut date).is_ok());
    assert!(check("show it again", &mut date).is_ok());
    let mut logo = [call("show_or_hide", json!({"item": "angi_logo", "visible": false}))];
    assert!(check("remove the Angie logo on the Angie panel", &mut logo).is_ok());
    assert!(check("remove the search bar in files", &mut logo).unwrap_err().1, "offered to Agent Angi");
    let mut color = [call("set_color", json!({"place": "network", "color": "red"}))];
    assert!(check("make the network text red", &mut color).is_err());
    assert!(check("make the network panel red", &mut color).is_ok());
}

#[test]
fn undo_is_understood_without_a_model_only_when_it_is_the_whole_request() {
    assert_eq!(plain_undo("Undo that, please!"), None.or(plain_undo("undo that")));
    assert_eq!(plain_undo("Undo."), Some(false));
    assert_eq!(plain_undo("undo everything"), Some(true));
    assert_eq!(plain_undo("undo the blue color but keep the theme"), None);
}

/// `AGX_ACTION_DUMP=FILE` writes what the server receives, for trying real models with it.
#[test]
fn dump_the_request_for_model_tests() {
    if let Some(path) = std::env::var_os("AGX_ACTION_DUMP") {
        let state = with_state("REQUEST", &now());
        std::fs::write(path, json!({"about": about(), "tools": tools(), "state": state}).to_string()).unwrap();
    }
}
