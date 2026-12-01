//! Maps a Claude Code hook event (JSON on stdin) to a notification decision.

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Done,
    Wait,
    Error,
    Test,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Done => "done",
            Kind::Wait => "wait",
            Kind::Error => "error",
            Kind::Test => "test",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub kind: Kind,
    pub reason: Option<String>,
    pub project: String,
    pub at_ms: u64,
}

impl Payload {
    pub fn to_json(&self) -> String {
        let mut v = json!({
            "v": 1,
            "kind": self.kind.as_str(),
            "project": self.project,
            "at": self.at_ms,
        });
        if let Some(reason) = &self.reason {
            v["reason"] = json!(reason);
        }
        v.to_string()
    }

    pub fn test(now_ms: u64) -> Payload {
        Payload {
            kind: Kind::Test,
            reason: None,
            project: String::new(),
            at_ms: now_ms,
        }
    }
}

pub struct Decision {
    pub payload: Option<Payload>,
    pub summary: String,
    /// Set for a Stop that will be sent: wait and check the transcript first (see settle.rs).
    pub settle: Option<Settle>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settle {
    pub transcript: Option<String>,
    /// A background task (a build, a server, a monitor) was still running at the Stop.
    pub background_running: bool,
}

const FINISHED: [&str; 7] = [
    "completed",
    "failed",
    "killed",
    "cancelled",
    "stopped",
    "done",
    "error",
];

/// Text from hook input that goes into the log: one line, no control characters.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect()
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// `project_dir` is `CLAUDE_PROJECT_DIR`, the folder the session started in. It names the project
/// better than `cwd`, which follows every `cd` during the session.
pub fn decide(input: &str, now_ms: u64, project_dir: Option<&str>) -> Decision {
    let Ok(v) = serde_json::from_str::<Value>(input) else {
        return Decision {
            payload: None,
            summary: "invalid-json".to_string(),
            settle: None,
        };
    };
    let event = clean(text(&v, "hook_event_name").unwrap_or("unknown"));
    let wait = |reason: &str| (Kind::Wait, Some(reason.to_string()));
    // Stops from a subagent or teammate carry agent_id. The main session's own Stop is the one
    // that matters. agent_type is not used: a main session started with --agent has it too.
    let from_agent = text(&v, "agent_id").is_some_and(|id| !id.is_empty());
    let mut settle = None;

    let (summary, outcome) = match event.as_str() {
        "Stop" => {
            let tasks = v
                .get("background_tasks")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            let working = tasks.iter().any(|t| {
                matches!(text(t, "type"), Some("subagent" | "workflow"))
                    && text(t, "status").is_none_or(|s| !FINISHED.contains(&s))
            });
            let list: Vec<String> = tasks
                .iter()
                .map(|t| {
                    format!(
                        "{}:{}",
                        clean(text(t, "type").unwrap_or("?")),
                        clean(text(t, "status").unwrap_or("?"))
                    )
                })
                .collect();
            let bg = if list.is_empty() {
                "-".to_string()
            } else {
                list.join(",")
            };
            settle = Some(Settle {
                transcript: text(&v, "transcript_path").map(str::to_string),
                background_running: tasks
                    .iter()
                    .any(|t| text(t, "status").is_none_or(|s| !FINISHED.contains(&s))),
            });
            (
                format!("Stop bg={bg}"),
                (!working && !from_agent).then_some((Kind::Done, None)),
            )
        }
        "StopFailure" => {
            let error = text(&v, "error").unwrap_or("unknown");
            let code =
                error.len() <= 40 && error.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            let reason = if code && !error.is_empty() {
                error
            } else {
                "unknown"
            };
            (
                format!("StopFailure {}", clean(error)),
                (!from_agent).then(|| (Kind::Error, Some(reason.to_string()))),
            )
        }
        "Notification" => {
            let kind = text(&v, "notification_type").unwrap_or("?");
            let outcome = match kind {
                "permission_prompt" => Some(wait("permission")),
                "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input" => {
                    Some(wait("question"))
                }
                _ => None,
            };
            (format!("Notification {}", clean(kind)), outcome)
        }
        "PreToolUse" => {
            let tool = text(&v, "tool_name").unwrap_or("?");
            let outcome = (tool == "AskUserQuestion").then(|| wait("question"));
            (format!("PreToolUse {}", clean(tool)), outcome)
        }
        _ => (event, None),
    };

    let project = project_dir
        .filter(|d| !d.is_empty())
        .map(project_from_cwd)
        .unwrap_or_else(|| project_from_cwd(text(&v, "cwd").unwrap_or("")));
    let mut summary = format!("{summary} p={}", clean(&project));
    if from_agent {
        summary.push_str(" agent");
    }

    Decision {
        settle: settle.filter(|_| outcome.is_some()),
        payload: outcome.map(|(kind, reason)| Payload {
            kind,
            reason,
            project,
            at_ms: now_ms,
        }),
        summary,
    }
}

pub fn project_from_cwd(cwd: &str) -> String {
    cwd.rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .chars()
        .take(60)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(input: &str) -> Decision {
        decide(input, 1_700_000_000_000, None)
    }

    fn sent(input: &str) -> Payload {
        run(input).payload.expect("expected a notification")
    }

    #[test]
    fn stop_without_background_tasks_is_done() {
        let p = sent(r#"{"hook_event_name":"Stop","cwd":"C:\\Users\\me\\Portfolio"}"#);
        assert_eq!(p.kind, Kind::Done);
        assert_eq!(p.reason, None);
        assert_eq!(p.project, "Portfolio");
        assert_eq!(p.at_ms, 1_700_000_000_000);
    }

    #[test]
    fn stop_with_running_subagent_is_skipped() {
        let d = run(
            r#"{"hook_event_name":"Stop","cwd":"/a/b","background_tasks":[{"type":"subagent","status":"running"}]}"#,
        );
        assert!(d.payload.is_none());
    }

    #[test]
    fn stop_with_workflow_without_status_is_skipped() {
        let d = run(
            r#"{"hook_event_name":"Stop","cwd":"/a/b","background_tasks":[{"type":"workflow"}]}"#,
        );
        assert!(d.payload.is_none());
        let d = run(
            r#"{"hook_event_name":"Stop","cwd":"/a/b","background_tasks":[{"type":"workflow","status":7}]}"#,
        );
        assert!(d.payload.is_none());
    }

    #[test]
    fn stop_with_completed_subagent_is_done() {
        for status in [
            "completed",
            "failed",
            "killed",
            "cancelled",
            "stopped",
            "done",
            "error",
        ] {
            let input = format!(
                r#"{{"hook_event_name":"Stop","cwd":"/a/b","background_tasks":[{{"type":"subagent","status":"{status}"}}]}}"#
            );
            assert_eq!(sent(&input).kind, Kind::Done, "status {status}");
        }
    }

    #[test]
    fn project_comes_from_the_session_start_folder_when_known() {
        let input = r#"{"hook_event_name":"Stop","cwd":"C:/Users/me/Desktop/kabar/e2e"}"#;
        let d = decide(input, 1, Some(r"C:\Users\me\Documents\Portfolio"));
        assert_eq!(d.payload.unwrap().project, "Portfolio");
        assert!(d.summary.contains("p=Portfolio"), "{}", d.summary);
        let d = decide(input, 1, Some(""));
        assert_eq!(d.payload.unwrap().project, "e2e");
    }

    #[test]
    fn a_stop_waits_to_settle_and_others_do_not() {
        let d = run(r#"{"hook_event_name":"Stop","cwd":"/a/p","transcript_path":"C:/t/s.jsonl"}"#);
        let settle = d.settle.expect("a Stop waits before notifying");
        assert_eq!(settle.transcript.as_deref(), Some("C:/t/s.jsonl"));
        assert!(!settle.background_running);
        let d = run(
            r#"{"hook_event_name":"Stop","cwd":"/a/p","background_tasks":[{"type":"shell","status":"running"}]}"#,
        );
        let settle = d.settle.expect("a Stop waits before notifying");
        assert_eq!(settle.transcript, None);
        assert!(settle.background_running);
        let d = run(
            r#"{"hook_event_name":"Stop","cwd":"/a/p","background_tasks":[{"type":"shell","status":"completed"}]}"#,
        );
        assert!(!d.settle.unwrap().background_running);
        for other in [
            r#"{"hook_event_name":"StopFailure","error":"rate_limit"}"#,
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#,
            r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#,
        ] {
            let d = run(other);
            assert!(d.payload.is_some() && d.settle.is_none(), "{other}");
        }
    }

    #[test]
    fn stop_with_shell_teammate_cloud_is_done() {
        let p = sent(
            r#"{"hook_event_name":"Stop","cwd":"/a/b","background_tasks":[
                {"type":"shell","status":"running"},
                {"type":"teammate","status":"running"},
                {"type":"cloud session","status":"running"}]}"#,
        );
        assert_eq!(p.kind, Kind::Done);
    }

    #[test]
    fn stop_failure_maps_error() {
        let p =
            sent(r#"{"hook_event_name":"StopFailure","error":"rate_limit","cwd":"/home/x/proj/"}"#);
        assert_eq!(p.kind, Kind::Error);
        assert_eq!(p.reason.as_deref(), Some("rate_limit"));
        assert_eq!(p.project, "proj");
    }

    #[test]
    fn stop_failure_without_error_is_unknown() {
        let p = sent(r#"{"hook_event_name":"StopFailure","cwd":"/x"}"#);
        assert_eq!(p.reason.as_deref(), Some("unknown"));
    }

    #[test]
    fn stop_from_subagent_is_skipped() {
        let d =
            run(r#"{"hook_event_name":"Stop","cwd":"/a","agent_id":"a1","agent_type":"Explore"}"#);
        assert!(d.payload.is_none());
        assert_eq!(d.summary, "Stop bg=- p=a agent");
    }

    #[test]
    fn stop_failure_from_subagent_is_skipped() {
        let d = run(
            r#"{"hook_event_name":"StopFailure","error":"rate_limit","cwd":"/a","agent_id":"a1"}"#,
        );
        assert!(d.payload.is_none());
        assert_eq!(d.summary, "StopFailure rate_limit p=a agent");
    }

    #[test]
    fn stop_failure_with_only_agent_type_is_sent() {
        let p = sent(
            r#"{"hook_event_name":"StopFailure","error":"rate_limit","cwd":"/a","agent_type":"main"}"#,
        );
        assert_eq!(p.kind, Kind::Error);
        let d = run(r#"{"hook_event_name":"Stop","cwd":"/a","agent_type":"main","agent_id":""}"#);
        assert!(d.payload.is_some());
        assert_eq!(d.summary, "Stop bg=- p=a");
    }

    #[test]
    fn notification_permission_from_subagent_is_sent() {
        let d = run(
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt","cwd":"/x","agent_id":"a1"}"#,
        );
        assert_eq!(d.payload.unwrap().reason.as_deref(), Some("permission"));
        assert_eq!(d.summary, "Notification permission_prompt p=x agent");
        let d = run(
            r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","cwd":"/x","agent_id":"a1"}"#,
        );
        assert!(d.payload.is_some());
        assert!(d.summary.ends_with(" agent"));
    }

    #[test]
    fn stop_failure_reason_is_a_short_code_or_unknown() {
        for error in ["", "Rate Limit", "a-b", &"x".repeat(41), "💥"] {
            let input = serde_json::json!({"hook_event_name":"StopFailure","error":error});
            let p = sent(&input.to_string());
            assert_eq!(p.reason.as_deref(), Some("unknown"), "{error:?}");
        }
        let long = "x".repeat(40);
        let input = serde_json::json!({"hook_event_name":"StopFailure","error":long});
        assert_eq!(
            sent(&input.to_string()).reason.as_deref(),
            Some(long.as_str())
        );
    }

    #[test]
    fn notification_permission_is_wait_permission() {
        let p = sent(
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt","cwd":"/x"}"#,
        );
        assert_eq!(p.kind, Kind::Wait);
        assert_eq!(p.reason.as_deref(), Some("permission"));
    }

    #[test]
    fn notification_question_types_are_wait_question() {
        for t in [
            "elicitation_dialog",
            "elicitation_url_dialog",
            "agent_needs_input",
        ] {
            let input = format!(
                r#"{{"hook_event_name":"Notification","notification_type":"{t}","cwd":"/x"}}"#
            );
            let p = sent(&input);
            assert_eq!(p.kind, Kind::Wait, "{t}");
            assert_eq!(p.reason.as_deref(), Some("question"), "{t}");
        }
    }

    #[test]
    fn notification_idle_and_auth_are_skipped() {
        for t in ["idle_prompt", "auth_success"] {
            let input =
                format!(r#"{{"hook_event_name":"Notification","notification_type":"{t}"}}"#);
            assert!(run(&input).payload.is_none(), "{t}");
        }
    }

    #[test]
    fn pretooluse_askuserquestion_is_wait_question() {
        let p =
            sent(r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","cwd":"/x"}"#);
        assert_eq!(p.kind, Kind::Wait);
        assert_eq!(p.reason.as_deref(), Some("question"));
    }

    #[test]
    fn pretooluse_other_tool_is_skipped() {
        let d = run(r#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#);
        assert!(d.payload.is_none());
        assert!(d.summary.contains("Bash"));
    }

    #[test]
    fn unknown_event_and_invalid_json_are_skipped() {
        assert!(
            run(r#"{"hook_event_name":"SessionStart"}"#)
                .payload
                .is_none()
        );
        assert!(run("{}").payload.is_none());
        let d = run("not json");
        assert!(d.payload.is_none());
        assert_eq!(d.summary, "invalid-json");
    }

    #[test]
    fn project_from_cwd_cases() {
        assert_eq!(project_from_cwd(r"C:\a\b\Portfolio\"), "Portfolio");
        assert_eq!(project_from_cwd("/a/b/c"), "c");
        assert_eq!(project_from_cwd(""), "");
        assert_eq!(project_from_cwd(&"é".repeat(70)), "é".repeat(60));
    }

    #[test]
    fn payload_json_shape() {
        let done: serde_json::Value =
            serde_json::from_str(&sent(r#"{"hook_event_name":"Stop","cwd":"/a/p"}"#).to_json())
                .unwrap();
        let mut keys: Vec<&str> = done
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect();
        keys.sort();
        assert_eq!(keys, ["at", "kind", "project", "v"]);
        assert_eq!(done["v"], 1);
        assert_eq!(done["kind"], "done");
        assert_eq!(done["project"], "p");
        assert_eq!(done["at"], 1_700_000_000_000u64);

        let wait: serde_json::Value = serde_json::from_str(
            &sent(r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#)
                .to_json(),
        )
        .unwrap();
        assert_eq!(wait["kind"], "wait");
        assert_eq!(wait["reason"], "permission");

        let test: serde_json::Value = serde_json::from_str(&Payload::test(5).to_json()).unwrap();
        assert_eq!(test["kind"], "test");
        assert_eq!(test["project"], "");
        assert_eq!(test["at"], 5);
        assert!(test.get("reason").is_none());
    }

    #[test]
    fn summary_lists_background_tasks() {
        let secret = "RAHASIA isi jawaban";
        let d = run(&format!(
            r#"{{"hook_event_name":"Stop","cwd":"/a","last_assistant_message":"{secret}","background_tasks":[{{"type":"subagent","status":"running"}}]}}"#
        ));
        assert!(d.summary.starts_with("Stop "));
        assert!(d.summary.contains("subagent:running"));
        assert!(!d.summary.contains("RAHASIA"));
        let d = run(r#"{"hook_event_name":"Stop","cwd":"/a"}"#);
        assert_eq!(d.summary, "Stop bg=- p=a");
    }
}
