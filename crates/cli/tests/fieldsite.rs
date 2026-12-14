//! A data-only environment pack installed and exercised through the same binary
//! and invented intake answers used by the walkthrough.
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

struct Demo(TempDir);

impl Demo {
    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rehearsal"));
        cmd.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env("REHEARSAL_KEYCHAIN", self.0.path().join("keys"))
            .arg("--data")
            .arg(self.0.path().join("data"));
        cmd
    }

    fn run(&self, args: &[&str]) -> String {
        let mut cmd = self.command();
        if args == ["intake"] {
            let file = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../integrations/examples/fieldsite-intake.txt");
            cmd.stdin(Stdio::from(std::fs::File::open(file).unwrap()));
        }
        let out = cmd.args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.command().arg("down").output();
    }
}

#[test]
fn custom_station_offers_four_choices_and_upload_time_changes_the_outcome() {
    let demo = Demo(tempfile::tempdir().unwrap());
    assert!(
        demo.run(&["pack", "add", "integrations/examples/fieldsite"])
            .contains("Installed fieldsite")
    );
    assert!(demo.run(&["intake"]).contains("Entity id: cedar-ridge"));
    let file = server::client::running_server(&demo.0.path().join("data")).unwrap();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{}", file.port);
    let view = |path: &str| {
        client
            .get(format!("{url}/view/{path}"))
            .bearer_auth(&file.token)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .unwrap()
    };
    let post = |path: &str, body: Value| {
        client
            .post(format!("{url}/{path}"))
            .bearer_auth(&file.token)
            .json(&body)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
    };
    let world = view("world");
    let packs = world["panels"]["packs"]["data"]["items"]
        .as_array()
        .unwrap();
    assert!(
        packs
            .iter()
            .any(|p| p["name"] == "fieldsite" && p["tier"] == 2)
    );
    // Seed and order match docs/custom-scenario.md. Starting now and asking
    // for a check tie in this sample. Preserve that result in the walkthrough.
    let first = simulate(&demo);
    assert_eq!(shares(&first), [0.6, 0.6, 0.35, 0.0]);

    // The agent hands in a relay log. A new observation alone cannot set the estimate.
    let note = include_str!("../../../integrations/examples/fieldsite-observation.txt");
    post("mcp/document", json!({"text": note}));
    let card = view("entity/cedar-ridge");
    let update = &card["overview"]["update"];
    assert_eq!(update["sample"], 7.0);
    assert!(update["token"].is_string());

    // The user confirms the proposed transfer time on the card. Hold the choices,
    // run count and seed fixed so that the only model input changing is time.
    let previous = &card["overview"]["estimate"];
    assert_eq!(previous["best"], 4.0);
    let mut range = previous.clone();
    range["best"] = update["sample"].clone();
    range["low"] = json!(3.0);
    range["high"] = json!(9.0);
    post(
        "intake",
        json!({
            "action":"estimate","entity":"cedar-ridge","previous":previous,"range":range,
            "reviewed":update["token"]
        }),
    );
    let corrected = view("entity/cedar-ridge");
    assert_eq!(corrected["overview"]["estimate"]["best"], 7.0);
    assert!(corrected["overview"]["update"].is_null());
    let second = simulate(&demo);
    let sensitivity = &second["shown"]["sensitivity"];
    assert_eq!(sensitivity["weakest"]["best"], 7.0);
    assert_eq!(sensitivity["low"]["value"], 3.0);
    assert_eq!(sensitivity["high"]["value"], 9.0);
    assert_eq!(shares(&second), [0.35, 0.175, 0.0, 0.0]);
    let replay: Value = serde_json::from_str(&demo.run(&[
        "simulate",
        "--job",
        first["job"].as_str().unwrap(),
        "--json",
    ]))
    .unwrap();
    assert_eq!(shares(&replay), shares(&first));
    assert_eq!(
        replay["shown"]["sensitivity"],
        first["shown"]["sensitivity"]
    );
    assert_eq!(replay["shown"]["sensitivity"]["weakest"]["best"], 4.0);
}

fn simulate(demo: &Demo) -> Value {
    let mut job: Value = serde_json::from_str(&demo.run(&[
        "simulate",
        "cedar-ridge",
        "fieldsite/upload_now",
        "fieldsite/batch_later",
        "fieldsite/check_signal",
        "fieldsite/hold",
        "--seed",
        "17",
        "--runs",
        "40",
        "--max",
        "40",
        "--wait",
        "0",
        "--json",
    ]))
    .unwrap();
    let until = Instant::now() + Duration::from_secs(120);
    while job["shown"]["state"] != "done" {
        assert!(Instant::now() < until, "{job}");
        std::thread::sleep(Duration::from_millis(150));
        job = serde_json::from_str(&demo.run(&[
            "simulate",
            "--job",
            job["job"].as_str().unwrap(),
            "--json",
        ]))
        .unwrap();
    }
    job
}

fn shares(job: &Value) -> [f64; 4] {
    let shown = &job["shown"];
    assert_eq!(shown["runs"]["done"], 480);
    assert_eq!(shown["runs"]["failed"], 0);
    assert_eq!(shown["lead"]["question"], "fieldsite/arrived-v1");
    assert_eq!(shown["lead"]["outcome"], "yes");
    let choices = shown["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    let share = |name: &str| {
        let row = choices.iter().find(|r| r["choice"] == name).unwrap();
        assert_eq!(row["failed"], 0);
        assert_eq!(row["done"], 40);
        row["lead"]["share"].as_f64().unwrap()
    };
    [
        share("fieldsite/upload_now"),
        share("fieldsite/check_signal"),
        share("fieldsite/batch_later"),
        share("fieldsite/hold"),
    ]
}
