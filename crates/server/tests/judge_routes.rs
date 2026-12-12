//! The judge's spot checks over real HTTP (package 3.3, Build 5): a judged settlement is
//! put to you through `GET /judge/checks`, with the reply's text and what each outcome
//! means, and answered through `POST /judge/checks/{id}`. An answer that disagrees with
//! the judge stops its rubric version.

mod support;

#[path = "support/judged.rs"]
mod judged;
use judged::judged_folder;
use support::*;

#[test]
fn a_spot_check_is_put_and_answered_through_the_server() {
    let root = folder("judge-routes");
    judged_folder(&root);
    let running = start_with(&root, vec![server::judge_routes::routes()], vec![]);
    let file = running.info().clone();

    let (code, body) = get(&file, "/judge/checks");
    assert_eq!(code, 200, "{body}");
    let listed: serde_json::Value = serde_json::from_str(&body).unwrap();
    let checks = listed["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1, "{listed}");
    let check = &checks[0];
    assert_eq!(check["rubric"], "people/stance");
    assert_eq!(check["outcome"], "5");
    assert_eq!(check["record"], "r-1");
    assert_eq!(check["reply"], "Yes, I will take it this week.");
    assert_eq!(check["outcomes"].as_array().unwrap().len(), 5);
    assert_eq!(listed["rubrics"][0]["stopped"], false);
    let id = check["id"].as_str().unwrap().to_owned();

    // Not an outcome of the rubric, and no such check: refused.
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/judge/checks/{id}"),
        &serde_json::json!({"said": "maybe"}),
    );
    assert_eq!(code, 400);
    let (code, _) = send_json(
        &file,
        "POST",
        "/judge/checks/none",
        &serde_json::json!({"said": "5"}),
    );
    assert_eq!(code, 404);

    // You read a doubt where the judge read agreement: 0 of 1, and the rubric stops.
    let (code, answered) = send_json(
        &file,
        "POST",
        &format!("/judge/checks/{id}"),
        &serde_json::json!({"said": "2"}),
    );
    assert_eq!(code, 200, "{answered}");
    assert_eq!(answered["check"]["said"], "2");
    assert_eq!(answered["agreement"]["stopped"], true);

    // Answered once.
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/judge/checks/{id}"),
        &serde_json::json!({"said": "5"}),
    );
    assert_eq!(code, 400);

    let (_, body) = get(&file, "/judge/checks");
    let listed: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(listed["checks"], serde_json::json!([]));
    assert_eq!(listed["rubrics"][0]["stopped"], true);
    assert_eq!(listed["rubrics"][0]["answered"], 1);
}

#[test]
fn a_folder_no_judge_has_run_in_has_no_checks() {
    let root = folder("judge-none");
    let running = start_with(&root, vec![server::judge_routes::routes()], vec![]);
    let file = running.info().clone();
    let (code, body) = get(&file, "/judge/checks");
    assert_eq!(code, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"checks": [], "rubrics": []})
    );
    let (code, _) = send_json(
        &file,
        "POST",
        "/judge/checks/x",
        &serde_json::json!({"said": "5"}),
    );
    assert_eq!(code, 404);
}
