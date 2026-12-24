//! Model Context Protocol server (Streamable HTTP transport, JSON responses).
//! Mounted at `/mcp` on the admin listener. Authenticate with `Authorization: Bearer nadi_…`.
//! Tools respect the token owner's role: viewers can read, editors can act.

use crate::api::{incidents, maintenance, monitors};
use crate::app::*;
use crate::auth::{CurrentUser, Role};
use crate::error::AppError;
use crate::models::MonitorInput;
use crate::util::parse_ts;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

const PROTOCOL: &str = "2025-06-18";

pub async fn handle(State(app): State<AppState>, user: CurrentUser, Json(body): Json<Value>) -> Response {
    match body {
        Value::Array(batch) => {
            let mut out = vec![];
            for msg in batch {
                if let Some(r) = dispatch(&app, &user, msg).await {
                    out.push(r);
                }
            }
            if out.is_empty() {
                StatusCode::ACCEPTED.into_response()
            } else {
                Json(Value::Array(out)).into_response()
            }
        }
        msg => match dispatch(&app, &user, msg).await {
            Some(r) => Json(r).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

pub async fn get_not_allowed() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, "nadi's MCP endpoint uses POST (Streamable HTTP, JSON responses).").into_response()
}

async fn dispatch(app: &AppState, user: &CurrentUser, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let id = id?; // notifications (no id) get no response
    let result = match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL);
            Ok(json!({
                "protocolVersion": requested,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "nadi", "title": "nadi uptime monitoring", "version": env!("CARGO_PKG_VERSION") },
                "instructions": format!(
                    "You are connected to nadi, the uptime monitor for {}. Use nadi_status first for an overview. \
                     Monitor statuses: up, down, pending (failing, not yet confirmed), maintenance, paused. \
                     Incident bodies and updates are Markdown. You are acting as {} with the {} role.",
                    app.site_name(), user.name, user.role.as_str()
                ),
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let res = call_tool(app, user, &name, &args).await;
            Ok(match res {
                Ok(v) => json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
                    "structuredContent": v,
                    "isError": false
                }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            })
        }
        "resources/list" => Ok(json!({ "resources": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        _ => Err(json!({ "code": -32601, "message": format!("Method not found: {method}") })),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    })
}

fn tool(name: &str, description: &str, props: Value, required: &[&str], read_only: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": props, "required": required },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": false },
    })
}

fn tools() -> Vec<Value> {
    let id = json!({ "type": "integer", "description": "Monitor id" });
    vec![
        tool("nadi_status", "Overall health: counts by status, monitors that are down or degraded, open incidents and active maintenance.", json!({}), &[], true),
        tool(
            "list_monitors",
            "List monitors with live status, latency and 24h uptime.",
            json!({ "status": { "type": "string", "enum": ["up", "down", "pending", "maintenance", "paused", "unknown"], "description": "Only monitors in this state" },
                    "search": { "type": "string", "description": "Case-insensitive match on name, target or group" } }),
            &[],
            true,
        ),
        tool("get_monitor", "Full detail for one monitor: config, live state, uptime 24h/7d/30d/90d, recent state changes and related incidents.", json!({ "id": id }), &["id"], true),
        tool(
            "get_response_times",
            "Bucketed response-time and availability series for a monitor.",
            json!({ "id": id, "hours": { "type": "integer", "default": 24, "maximum": 2160 } }),
            &["id"],
            true,
        ),
        tool(
            "create_monitor",
            "Create a monitor. kind: http | keyword | json | tls | domain | tcp | ping | dns | push. target: URL for http/keyword/json, a domain name for domain (watches when its registration expires), host or host:port for tls (watches an SSL certificate), host:port for tcp, hostname for ping/dns.",
            json!({
                "name": { "type": "string" }, "kind": { "type": "string", "enum": ["http", "keyword", "json", "tls", "domain", "tcp", "ping", "dns", "push"] },
                "target": { "type": "string" }, "interval_s": { "type": "integer", "default": 60 }, "timeout_s": { "type": "integer", "default": 10 },
                "retries": { "type": "integer", "default": 1 }, "group_name": { "type": "string" },
                "config": { "type": "object", "description": "http: method, headers, body, expected_status (e.g. \"200-299\"), follow_redirects, ignore_tls, cert_expiry_days. keyword: keyword, keyword_invert. json: json_path (e.g. data.status), json_rule (equals, not_equals, contains, greater, at_least, less, at_most, exists), json_value. domain: domain_expiry_days. tls: starttls (auto, none, smtp, imap, pop3, postgres), ignore_tls, cert_expiry_days. dns: record_type, resolver, expected. All except push and domain: second_location (auto, never)." }
            }),
            &["name", "kind"],
            false,
        ),
        tool("pause_monitor", "Pause checks for a monitor.", json!({ "id": id }), &["id"], false),
        tool("resume_monitor", "Resume checks for a paused monitor.", json!({ "id": id }), &["id"], false),
        tool(
            "list_incidents",
            "List incidents, newest first.",
            json!({ "status": { "type": "string", "enum": ["open", "resolved", "all"], "default": "open" },
                    "query": { "type": "string", "description": "Search in titles, reports, tags and monitor names" }, "tag": { "type": "string", "description": "One or more tags, separated by commas" },
                    "from": { "type": "string", "description": "Opened at or after this ISO 8601 time" }, "to": { "type": "string", "description": "Opened before this ISO 8601 time" },
                    "limit": { "type": "integer", "default": 20 } }),
            &[],
            true,
        ),
        tool("get_incident", "An incident with its Markdown report, timeline of updates and affected monitors.", json!({ "id": { "type": "integer" } }), &["id"], true),
        tool(
            "create_incident",
            "Open an incident. visibility 'public' shows it on status pages and emails subscribers; 'internal' keeps it to the team.",
            json!({
                "title": { "type": "string" }, "body": { "type": "string", "description": "Markdown report" },
                "severity": { "type": "string", "enum": ["minor", "major", "critical"], "default": "major" },
                "visibility": { "type": "string", "enum": ["internal", "public"], "default": "internal" },
                "status": { "type": "string", "enum": ["investigating", "identified", "monitoring", "resolved"], "default": "investigating" },
                "monitor_ids": { "type": "array", "items": { "type": "integer" } },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "Short labels, such as database or network" },
                "notify": { "type": "boolean", "default": true }
            }),
            &["title"],
            false,
        ),
        tool(
            "update_incident",
            "Post a timeline update to an incident and set its status. Use status 'resolved' to close it.",
            json!({ "id": { "type": "integer" }, "status": { "type": "string", "enum": ["investigating", "identified", "monitoring", "resolved"] },
                    "message": { "type": "string", "description": "Markdown" }, "notify": { "type": "boolean", "default": true } }),
            &["id", "status", "message"],
            false,
        ),
        tool("acknowledge_incident", "Acknowledge an incident as the token owner.", json!({ "id": { "type": "integer" } }), &["id"], false),
        tool("list_maintenance", "Scheduled, in-progress and past maintenance windows.", json!({}), &[], true),
        tool(
            "schedule_maintenance",
            "Schedule a maintenance window. Alerts are suppressed for affected monitors and subscribers are notified.",
            json!({
                "title": { "type": "string" }, "description": { "type": "string" },
                "starts_at": { "type": "string", "description": "RFC 3339 time, e.g. 2026-12-24T22:00:00Z" },
                "ends_at": { "type": "string", "description": "RFC 3339 time" },
                "monitor_ids": { "type": "array", "items": { "type": "integer" } },
                "notify": { "type": "boolean", "default": true }
            }),
            &["title", "starts_at", "ends_at", "monitor_ids"],
            false,
        ),
    ]
}

fn arg_id(args: &Value) -> Result<i64, String> {
    args.get("id").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).ok_or_else(|| "missing integer 'id'".to_string())
}

fn err(e: AppError) -> String {
    e.message()
}

async fn call_tool(app: &AppState, user: &CurrentUser, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "nadi_status" => {
            let o = monitors::overview(app, Role::Viewer).await.map_err(err)?;
            let problems: Vec<Value> = o["monitors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| matches!(m["status"].as_i64(), Some(0) | Some(2)))
                .map(compact_monitor)
                .collect();
            let open = incidents::list_incidents(app, &incidents::ListQuery { status: Some("open".into()), limit: Some(20), ..Default::default() }).await.map_err(err)?;
            let maint: Vec<_> = maintenance::list_all(app).await.map_err(err)?.into_iter().filter(|m| m.state != "completed").collect();
            Ok(json!({ "summary": o["summary"], "total_monitors": o["total"], "problems": problems, "open_incidents": open, "maintenance": maint }))
        }
        "list_monitors" => {
            let o = monitors::overview(app, Role::Viewer).await.map_err(err)?;
            let want = args.get("status").and_then(|v| v.as_str());
            let q = args.get("search").and_then(|v| v.as_str()).map(|s| s.to_lowercase());
            let list: Vec<Value> = o["monitors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| want.map(|w| status_label(m["status"].as_i64().unwrap_or(-1) as i8) == w).unwrap_or(true))
                .filter(|m| {
                    q.as_ref()
                        .map(|q| {
                            let mm = &m["monitor"];
                            [&mm["name"], &mm["target"], &mm["group_name"]].iter().any(|v| v.as_str().unwrap_or("").to_lowercase().contains(q))
                        })
                        .unwrap_or(true)
                })
                .map(compact_monitor)
                .collect();
            Ok(json!({ "monitors": list }))
        }
        "get_monitor" => {
            let mut d = monitors::detail_value(app, arg_id(args)?, Role::Viewer).await.map_err(err)?;
            if let Some(l) = d.get_mut("live") {
                l.as_object_mut().map(|o| o.remove("recent"));
            }
            d.as_object_mut().map(|o| o.remove("daily"));
            Ok(d)
        }
        "get_response_times" => {
            let id = arg_id(args)?;
            let hours = args.get("hours").and_then(|v| v.as_i64()).unwrap_or(24);
            let axum::Json(v) = monitors::heartbeats(
                State(app.clone()),
                user.clone(),
                axum::extract::Path(id),
                axum::extract::Query(monitors::BeatQuery { hours: Some(hours), points: Some(60) }),
            )
            .await
            .map_err(err)?;
            Ok(v)
        }
        "create_monitor" => {
            user.require(Role::Editor).map_err(err)?;
            let input: MonitorInput = serde_json::from_value(args.clone()).map_err(|e| format!("invalid arguments: {e}"))?;
            let m = monitors::create_monitor(app, input).await.map_err(err)?;
            Ok(json!({ "created": m, "url": format!("{}/monitors/{}", app.base_url(), m.id) }))
        }
        "pause_monitor" | "resume_monitor" => {
            user.require(Role::Editor).map_err(err)?;
            let id = arg_id(args)?;
            monitors::set_paused(app, id, name == "pause_monitor").await.map_err(err)?;
            Ok(json!({ "ok": true, "id": id, "paused": name == "pause_monitor" }))
        }
        "list_incidents" => {
            let text = |k: &str| args.get(k).and_then(|v| v.as_str()).map(String::from);
            let time = |k: &str| args.get(k).and_then(parse_ts);
            let q = incidents::ListQuery {
                status: text("status").or_else(|| Some("open".into())),
                q: text("query"),
                tag: text("tag"),
                from: time("from"),
                to: time("to"),
                limit: args.get("limit").and_then(|v| v.as_i64()).or(Some(20)),
            };
            Ok(json!({ "incidents": incidents::list_incidents(app, &q).await.map_err(err)? }))
        }
        "get_incident" => {
            let mut d = incidents::detail_value(app, arg_id(args)?).await.map_err(err)?;
            if let Some(o) = d.as_object_mut() {
                o.remove("body_html");
            }
            if let Some(ups) = d["updates"].as_array_mut() {
                for u in ups {
                    u.as_object_mut().map(|o| o.remove("body_html"));
                }
            }
            Ok(d)
        }
        "create_incident" => {
            let input: incidents::IncidentInput = serde_json::from_value(args.clone()).map_err(|e| format!("invalid arguments: {e}"))?;
            let i = incidents::create_incident(app, user, input).await.map_err(err)?;
            Ok(json!({ "created": i, "url": format!("{}/incidents/{}", app.base_url(), i.id) }))
        }
        "update_incident" => {
            let id = arg_id(args)?;
            let input = incidents::UpdateInput {
                status: args.get("status").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                body: args.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                notify: args.get("notify").and_then(|v| v.as_bool()).unwrap_or(true),
            };
            let i = incidents::add_update(app, user, id, input).await.map_err(err)?;
            Ok(json!({ "incident": i }))
        }
        "acknowledge_incident" => {
            let id = arg_id(args)?;
            incidents::acknowledge_incident(app, user, id).await.map_err(err)?;
            Ok(json!({ "ok": true, "id": id }))
        }
        "list_maintenance" => Ok(json!({ "maintenance": maintenance::list_all(app).await.map_err(err)? })),
        "schedule_maintenance" => {
            let input: maintenance::MaintenanceInput = serde_json::from_value(args.clone()).map_err(|e| format!("invalid arguments: {e}"))?;
            let id = maintenance::create_maintenance(app, user, input).await.map_err(err)?;
            Ok(json!({ "ok": true, "id": id }))
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

fn compact_monitor(m: &Value) -> Value {
    let mm = &m["monitor"];
    json!({
        "id": mm["id"], "name": mm["name"], "kind": mm["kind"], "target": mm["target"], "group": mm["group_name"],
        "status": status_label(m["status"].as_i64().unwrap_or(-1) as i8),
        "since": m["live"]["since"], "latency_ms": m["live"]["latency_ms"], "message": m["live"]["message"],
        "uptime_24h": m["uptime_24h"],
    })
}
