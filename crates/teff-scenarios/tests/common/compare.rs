use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use teff_service::DocumentView;

#[derive(Default)]
pub struct IdComparison {
    pub aliases: BTreeMap<String, String>,
    pub dynamic_roots: BTreeSet<String>,
}

impl IdComparison {
    pub fn generated(
        mcp: &teff_service::DiscussionView,
        desktop: &teff_service::DiscussionView,
    ) -> Self {
        let mut comparison = Self::default();
        comparison
            .aliases
            .insert(desktop.id.clone(), mcp.id.clone());
        comparison
            .aliases
            .insert(desktop.occurrence.clone(), mcp.occurrence.clone());
        comparison.dynamic_roots.insert(mcp.id.clone());
        comparison.dynamic_roots.insert(desktop.id.clone());
        comparison
    }
}

fn normalize_json(value: &mut Value, aliases: &BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            for (from, to) in aliases {
                let replaced = text.replace(from.as_str(), to.as_str());
                *text = replaced;
            }
        }
        Value::Array(values) => {
            for value in values {
                normalize_json(value, aliases);
            }
        }
        Value::Object(values) => {
            for value in values.values_mut() {
                normalize_json(value, aliases);
            }
        }
        _ => {}
    }
}

fn sort_json(array: &mut [Value]) {
    array.sort_by_key(|value| value.to_string());
}

pub fn domain_snapshot(view: &DocumentView, comparison: &IdComparison) -> Value {
    let dynamic_summaries: Vec<(String, String)> = view
        .discussions
        .iter()
        .filter(|discussion| comparison.dynamic_roots.contains(&discussion.id))
        .map(|discussion| (discussion.id.clone(), discussion.summary.clone()))
        .collect();
    let mut value = serde_json::to_value(view).expect("serialize document view");
    {
        let object = value.as_object_mut().expect("document object");
        let public_markdown = object
            .get("public_markdown")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(public_markdown) = public_markdown {
            let mut normalized = public_markdown;
            for (id, summary) in &dynamic_summaries {
                let header = format!("[^teff-{id}]: {summary}");
                let replacement = format!("[^teff-{id}]: <dynamic-summary>");
                normalized = normalized.replace(header.as_str(), replacement.as_str());
            }
            object.insert("public_markdown".to_owned(), Value::String(normalized));
        }
        object.remove("path");
        object.remove("content_token");
        object.remove("raw_bytes");
        let discussions = object
            .get_mut("discussions")
            .and_then(Value::as_array_mut)
            .expect("discussion array");
        for discussion in discussions.iter_mut() {
            let id = discussion["id"].as_str().expect("discussion ID").to_owned();
            let dynamic = comparison.dynamic_roots.contains(&id);
            if dynamic {
                discussion["summary"] = json!("<dynamic-summary>");
            }
            let root = discussion["root"].clone();
            let computed = discussion["computed_root"].clone();
            let present = root.is_string() && computed.is_string();
            let intact = present && root == computed;
            discussion["root_state"] = json!({ "present": present, "intact": intact });
            if dynamic {
                // UUIDv7 event IDs make these digests channel-specific. Compare
                // presence and integrity here; stable discussions retain exact digests.
                discussion["root"] = json!("<dynamic-root>");
                discussion["computed_root"] = json!("<dynamic-root>");
            }
            if let Some(events) = discussion["events"].as_array_mut() {
                for event in events.iter_mut() {
                    if let Some(object) = event.as_object_mut() {
                        object.remove("id");
                    }
                    if let Some(attributes) = event["attributes"].as_array_mut() {
                        for attribute in attributes {
                            if attribute["name"] == "id" {
                                attribute["value"] = json!("<event-id>");
                            }
                        }
                    }
                }
                sort_json(events);
            }
            if let Some(proposals) = discussion["proposals"].as_array_mut() {
                sort_json(proposals);
            }
        }
        sort_json(discussions);
        for key in ["conflicts", "diagnostics"] {
            if let Some(array) = object.get_mut(key).and_then(Value::as_array_mut) {
                sort_json(array);
            }
        }
    }
    normalize_json(&mut value, &comparison.aliases);
    if let Some(discussions) = value["discussions"].as_array_mut() {
        sort_json(discussions);
    }
    value
}

pub fn assert_domain_pair(mcp: &DocumentView, desktop: &DocumentView, comparison: &IdComparison) {
    let mcp_snapshot = domain_snapshot(mcp, comparison);
    let desktop_snapshot = domain_snapshot(desktop, comparison);
    if mcp_snapshot != desktop_snapshot {
        panic!(
            "domain state mismatch\nMCP:\n{}\nDESKTOP:\n{}",
            serde_json::to_string_pretty(&mcp_snapshot).expect("format snapshot"),
            serde_json::to_string_pretty(&desktop_snapshot).expect("format snapshot")
        );
    }
}

pub fn comment_comparison(
    initial: &DocumentView,
    mcp: &DocumentView,
    desktop: &DocumentView,
) -> IdComparison {
    let initial_ids: BTreeSet<&str> = initial
        .discussions
        .iter()
        .map(|discussion| discussion.id.as_str())
        .collect();
    let mcp_new = mcp
        .discussions
        .iter()
        .find(|discussion| !initial_ids.contains(discussion.id.as_str()))
        .expect("MCP comment discussion");
    let desktop_new = desktop
        .discussions
        .iter()
        .find(|discussion| !initial_ids.contains(discussion.id.as_str()))
        .expect("desktop comment discussion");
    IdComparison::generated(mcp_new, desktop_new)
}
