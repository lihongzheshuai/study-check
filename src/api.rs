use crate::db::{parse_item_line, Db, ExportSubject};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Embed)]
#[folder = "public"]
struct PublicAssets;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub db_path: PathBuf,
}

type ApiResult<T> = Result<Json<T>, (StatusCode, Json<Value>)>;

fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

#[derive(Deserialize)]
struct BootstrapQuery {
    subject_id: Option<i64>,
}

#[derive(Deserialize)]
struct ExportQuery {
    format: Option<String>,
    scope: Option<String>,
    filter: Option<String>,
    subject_id: Option<i64>,
    include_detail: Option<String>,
}

#[derive(Deserialize)]
struct TogglePayload {
    checked: Option<bool>,
}

#[derive(Deserialize)]
struct CheckAllPayload {
    checked: Option<bool>,
}

#[derive(Deserialize)]
struct CreateSubjectPayload {
    name: Option<String>,
    version: Option<String>,
    icon: Option<String>,
    outline: Option<String>,
}

#[derive(Deserialize)]
struct UpdateSubjectPayload {
    name: Option<String>,
    version: Option<String>,
    icon: Option<String>,
    visible: Option<bool>,
}

#[derive(Deserialize)]
struct OutlinePayload {
    outline: Option<String>,
}

#[derive(Deserialize)]
struct CreateUnitPayload {
    subject_id: Option<i64>,
    title: Option<String>,
}

#[derive(Deserialize)]
struct TitlePayload {
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LessonItemInput {
    Line(String),
    Obj {
        tag: Option<String>,
        content: Option<String>,
    },
}

#[derive(Deserialize)]
struct CreateLessonPayload {
    unit_id: Option<i64>,
    title: Option<String>,
    items: Option<Vec<LessonItemInput>>,
}

#[derive(Deserialize)]
struct CreateItemPayload {
    lesson_id: Option<i64>,
    tag: Option<String>,
    content: Option<String>,
    detail: Option<String>,
    note: Option<String>,
}

#[derive(Deserialize)]
struct UpdateItemPayload {
    tag: Option<String>,
    content: Option<String>,
    detail: Option<String>,
    note: Option<String>,
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "app": "study-check",
        "version": env!("CARGO_PKG_VERSION"),
        "dbPath": state.db_path.display().to_string()
    }))
}

async fn get_bootstrap(
    State(state): State<AppState>,
    Query(q): Query<BootstrapQuery>,
) -> ApiResult<Value> {
    let data = state
        .db
        .bootstrap(q.subject_id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::to_value(data).unwrap_or_else(|_| json!({}))))
}

async fn toggle_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Option<Json<TogglePayload>>,
) -> ApiResult<Value> {
    let explicit = payload.and_then(|p| p.0.checked);
    match state
        .db
        .toggle_item(id, explicit)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?
    {
        Some(res) => Ok(Json(serde_json::to_value(res).unwrap_or_else(|_| json!({})))),
        None => Err(api_err(StatusCode::NOT_FOUND, "知识点不存在")),
    }
}

async fn check_all_lesson(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<CheckAllPayload>,
) -> ApiResult<Value> {
    state
        .db
        .check_all_lesson(id, payload.checked.unwrap_or(false))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn reset_subject(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Value> {
    let ok = state
        .db
        .reset_subject(id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !ok {
        return Err(api_err(StatusCode::NOT_FOUND, "学科不存在"));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn create_subject(
    State(state): State<AppState>,
    Json(payload): Json<CreateSubjectPayload>,
) -> ApiResult<Value> {
    let name = payload.name.unwrap_or_default();
    if name.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "请输入学科名称"));
    }
    let sid = state
        .db
        .create_subject(
            &name,
            payload.version.as_deref().unwrap_or(""),
            payload.icon.as_deref().unwrap_or("📘"),
            payload.outline.as_deref(),
        )
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true, "subjectId": sid })))
}

async fn update_subject(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<UpdateSubjectPayload>,
) -> ApiResult<Value> {
    state
        .db
        .update_subject(
            id,
            payload.name.as_deref(),
            payload.version.as_deref(),
            payload.icon.as_deref(),
            payload.visible,
        )
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_subject(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Value> {
    state
        .db
        .delete_subject(id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn get_outline(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Value> {
    let outline = state
        .db
        .export_outline(id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "outline": outline })))
}

async fn put_outline(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<OutlinePayload>,
) -> ApiResult<Value> {
    let Some(outline) = payload.outline else {
        return Err(api_err(StatusCode::BAD_REQUEST, "大纲内容格式错误"));
    };
    state
        .db
        .sync_outline(id, &outline)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn create_unit(
    State(state): State<AppState>,
    Json(payload): Json<CreateUnitPayload>,
) -> ApiResult<Value> {
    let Some(subject_id) = payload.subject_id else {
        return Err(api_err(StatusCode::BAD_REQUEST, "缺少学科 ID"));
    };
    let title = payload.title.unwrap_or_default();
    if title.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "单元名称不能为空"));
    }
    let id = state
        .db
        .create_unit(subject_id, &title)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

async fn update_unit(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<TitlePayload>,
) -> ApiResult<Value> {
    let title = payload.title.unwrap_or_default();
    if title.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "单元名称不能为空"));
    }
    state
        .db
        .update_unit(id, &title)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_unit(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Value> {
    state
        .db
        .delete_unit(id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn create_lesson(
    State(state): State<AppState>,
    Json(payload): Json<CreateLessonPayload>,
) -> ApiResult<Value> {
    let Some(unit_id) = payload.unit_id else {
        return Err(api_err(StatusCode::BAD_REQUEST, "缺少单元 ID"));
    };
    let title = payload.title.unwrap_or_default();
    if title.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "课文/小节名称不能为空"));
    }

    let mut parsed_items: Vec<(String, String)> = Vec::new();
    for raw in payload.items.unwrap_or_default() {
        match raw {
            LessonItemInput::Line(line) => {
                let (tag, content, _) = parse_item_line(&line);
                if !content.is_empty() {
                    parsed_items.push((tag, content));
                }
            }
            LessonItemInput::Obj { tag, content } => {
                let c = content.unwrap_or_default();
                if !c.trim().is_empty() {
                    parsed_items.push((tag.unwrap_or_else(|| "要点".to_string()), c));
                }
            }
        }
    }

    match state
        .db
        .create_lesson(unit_id, &title, &parsed_items)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?
    {
        Some(id) => Ok(Json(json!({ "ok": true, "id": id }))),
        None => Err(api_err(StatusCode::NOT_FOUND, "所属单元不存在")),
    }
}

async fn update_lesson(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<TitlePayload>,
) -> ApiResult<Value> {
    let title = payload.title.unwrap_or_default();
    if title.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "课文/小节名称不能为空"));
    }
    state
        .db
        .update_lesson(id, &title)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_lesson(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Value> {
    state
        .db
        .delete_lesson(id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn create_item(
    State(state): State<AppState>,
    Json(payload): Json<CreateItemPayload>,
) -> ApiResult<Value> {
    let Some(lesson_id) = payload.lesson_id else {
        return Err(api_err(StatusCode::BAD_REQUEST, "缺少课文 ID"));
    };
    let content = payload.content.unwrap_or_default();
    if content.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "知识点内容不能为空"));
    }
    match state
        .db
        .create_item(
            lesson_id,
            payload.tag.as_deref().unwrap_or("要点"),
            &content,
            payload.detail.as_deref().unwrap_or(""),
            payload.note.as_deref().unwrap_or(""),
        )
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?
    {
        Some(id) => Ok(Json(json!({ "ok": true, "id": id }))),
        None => Err(api_err(StatusCode::NOT_FOUND, "所属课文/小节不存在")),
    }
}

async fn update_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<UpdateItemPayload>,
) -> ApiResult<Value> {
    if let Some(ref c) = payload.content {
        if c.trim().is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "知识点内容不能为空"));
        }
    }
    state
        .db
        .update_item(
            id,
            payload.tag.as_deref(),
            payload.content.as_deref(),
            payload.detail.as_deref(),
            payload.note.as_deref(),
        )
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Value> {
    state
        .db
        .delete_item(id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "study-check".to_string()
    } else {
        trimmed.to_string()
    }
}

fn percent_encode_utf8(input: &str) -> String {
    let mut out = String::new();
    for b in input.as_bytes() {
        let is_unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn escape_html_str(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn escape_csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn render_export_markdown(subjects: &[ExportSubject], only_todo: bool, include_detail: bool) -> String {
    let mut lines = Vec::new();
    let suffix = if only_todo { "（仅未完成项）" } else { "" };
    for (idx, sub) in subjects.iter().enumerate() {
        if idx > 0 {
            lines.push("---".to_string());
            lines.push(String::new());
        }
        let ver = if sub.version.is_empty() {
            String::new()
        } else {
            format!(" · {}", sub.version)
        };
        let pct = if sub.total_items > 0 {
            (sub.checked_items * 100) / sub.total_items
        } else {
            0
        };
        lines.push(format!("# {}{ver} 复习清单{suffix}", sub.name));
        lines.push(format!(
            "> 掌握进度：{}/{} ({pct}%)",
            sub.checked_items, sub.total_items
        ));
        lines.push(String::new());

        if sub.units.is_empty() {
            lines.push("_暂无待导出条目_".to_string());
            lines.push(String::new());
            continue;
        }

        for u in &sub.units {
            lines.push(format!("## {}", u.title));
            for l in &u.lessons {
                lines.push(format!("### {}", l.title));
                for it in &l.items {
                    let mark = if it.checked == 1 { "x" } else { " " };
                    let note = if it.note.is_empty() {
                        String::new()
                    } else {
                        format!(" （备注：{}）", it.note)
                    };
                    lines.push(format!("- [{mark}] [{}] {}{note}", it.tag, it.content));
                    if include_detail && !it.detail.trim().is_empty() {
                        for dline in it.detail.lines() {
                            let dl = dline.trim();
                            if !dl.is_empty() {
                                lines.push(format!("  > {dl}"));
                            }
                        }
                    }
                }
                lines.push(String::new());
            }
        }
    }
    lines.join("\n")
}

fn render_export_csv(subjects: &[ExportSubject], include_detail: bool) -> String {
    let mut out = if include_detail {
        String::from("\u{FEFF}学科,单元,课文/小节,分类,知识点,考点对照,掌握状态,备注\r\n")
    } else {
        String::from("\u{FEFF}学科,单元,课文/小节,分类,知识点,掌握状态,备注\r\n")
    };
    for sub in subjects {
        for u in &sub.units {
            for l in &u.lessons {
                for it in &l.items {
                    let status = if it.checked == 1 { "已掌握" } else { "未完成" };
                    let row = if include_detail {
                        [
                            escape_csv_cell(&sub.name),
                            escape_csv_cell(&u.title),
                            escape_csv_cell(&l.title),
                            escape_csv_cell(&it.tag),
                            escape_csv_cell(&it.content),
                            escape_csv_cell(&it.detail),
                            status.to_string(),
                            escape_csv_cell(&it.note),
                        ]
                        .join(",")
                    } else {
                        [
                            escape_csv_cell(&sub.name),
                            escape_csv_cell(&u.title),
                            escape_csv_cell(&l.title),
                            escape_csv_cell(&it.tag),
                            escape_csv_cell(&it.content),
                            status.to_string(),
                            escape_csv_cell(&it.note),
                        ]
                        .join(",")
                    };
                    out.push_str(&row);
                    out.push_str("\r\n");
                }
            }
        }
    }
    out
}

fn parse_word_pinyin_line(line: &str) -> Option<Vec<(&str, &str)>> {
    let parts: Vec<&str> = line.split(" · ").map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let mut pairs = Vec::with_capacity(parts.len());
    for part in parts {
        let open = part.find('(')?;
        let close = part.rfind(')')?;
        if open == 0 || close != part.len() - 1 || close <= open + 1 {
            return None;
        }
        let word = part[..open].trim();
        let py = part[open + 1..close].trim();
        if word.is_empty() || py.is_empty() || word.contains('(') || py.contains('(') {
            return None;
        }
        // Only treat compact vocabulary-pinyin entries as chips
        if word.chars().count() > 10 || py.chars().any(|c| c == '，' || c == '；' || c == '：') {
            return None;
        }
        pairs.push((word, py));
    }
    Some(pairs)
}

fn render_export_detail_html(detail: &str) -> String {
    let mut html = String::from("<div class=\"detail-box\">");
    for raw in detail.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('【') && line.ends_with('】') {
            let is_warn = line.contains("易错")
                || line.contains("错题")
                || line.contains("补漏")
                || line.contains("错别字")
                || line.contains("避坑")
                || line.contains("纠错")
                || line.contains("易混");
            let cls = if is_warn {
                "detail-sec is-warn"
            } else {
                "detail-sec"
            };
            html.push_str(&format!("<div class=\"{cls}\">{}</div>", escape_html_str(line)));
        } else if let Some(pairs) = parse_word_pinyin_line(line) {
            html.push_str("<div class=\"word-grid\">");
            for (w, py) in pairs {
                html.push_str(&format!(
                    "<span class=\"word-chip\"><b>{}</b><em>{}</em></span>",
                    escape_html_str(w),
                    escape_html_str(py)
                ));
            }
            html.push_str("</div>");
        } else if let Some(rest) = line.strip_prefix("· ") {
            if let Some(colon_idx) = rest.find('：') {
                let key = &rest[..colon_idx];
                if key.chars().count() <= 14 {
                    let val = &rest[colon_idx + '：'.len_utf8()..];
                    html.push_str(&format!(
                        "<div class=\"detail-bullet\"><span class=\"detail-k\">{}：</span>{}</div>",
                        escape_html_str(key),
                        escape_html_str(val)
                    ));
                    continue;
                }
            }
            html.push_str(&format!(
                "<div class=\"detail-bullet\">{}</div>",
                escape_html_str(rest)
            ));
        } else {
            html.push_str(&format!(
                "<div class=\"detail-line\">{}</div>",
                escape_html_str(line)
            ));
        }
    }
    html.push_str("</div>");
    html
}

fn render_export_html(subjects: &[ExportSubject], only_todo: bool, include_detail: bool) -> String {
    let scope_note = if only_todo { "仅未完成项" } else { "全部知识点" };
    let detail_note = if include_detail { "含考点对照" } else { "精简清单" };
    let doc_title = if subjects.len() == 1 {
        format!("{} — 复习清单", subjects[0].name)
    } else {
        "全科知识点复习清单".to_string()
    };

    let mut body = String::new();
    for (s_idx, sub) in subjects.iter().enumerate() {
        let pct = if sub.total_items > 0 {
            (sub.checked_items * 100) / sub.total_items
        } else {
            0
        };
        let page_break = if s_idx > 0 { " style=\"page-break-before: always;\"" } else { "" };
        body.push_str(&format!(
            "<section class=\"subject-block\"{page_break}><div class=\"subject-head\"><h1>{}</h1><div class=\"meta\">{} · 范围：{} · {} · 进度：{}/{}（{}%）</div></div>",
            escape_html_str(&sub.name),
            escape_html_str(if sub.version.is_empty() { "标准清单" } else { &sub.version }),
            scope_note,
            detail_note,
            sub.checked_items,
            sub.total_items,
            pct
        ));

        if sub.units.is_empty() {
            body.push_str("<p class=\"empty\">当前条件下暂无条目。</p>");
        } else {
            for u in &sub.units {
                body.push_str(&format!(
                    "<div class=\"unit\"><h2>{}</h2>",
                    escape_html_str(&u.title)
                ));
                for l in &u.lessons {
                    body.push_str(&format!(
                        "<div class=\"lesson\"><h3>{}</h3><ul>",
                        escape_html_str(&l.title)
                    ));
                    for it in &l.items {
                        let box_mark = if it.checked == 1 { "☑" } else { "☐" };
                        let checked_cls = if it.checked == 1 { " class=\"done\"" } else { "" };
                        let note_html = if it.note.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "<div class=\"note\">备注：{}</div>",
                                escape_html_str(&it.note)
                            )
                        };
                        let detail_html = if include_detail && !it.detail.trim().is_empty() {
                            render_export_detail_html(&it.detail)
                        } else {
                            String::new()
                        };
                        body.push_str(&format!(
                            "<li{checked_cls}><span class=\"box\">{box_mark}</span><span class=\"tag\">{}</span><div class=\"txt\"><span class=\"item-main-text\">{}</span>{note_html}{detail_html}</div></li>",
                            escape_html_str(&it.tag),
                            escape_html_str(&it.content)
                        ));
                    }
                    body.push_str("</ul></div>");
                }
                body.push_str("</div>");
            }
        }
        body.push_str("</section>");
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>{title}</title>
<style>
  @page {{ size: A4; margin: 14mm 12mm; }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; padding: 24px; font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Microsoft YaHei", sans-serif; color: #18211d; background: #f6f8f7; line-height: 1.5; font-size: 14px; }}
  .sheet {{ max-width: 820px; margin: 0 auto; background: #fff; padding: 28px 32px; border: 1px solid #e2e6e3; border-radius: 10px; }}
  .toolbar {{ max-width: 820px; margin: 0 auto 14px; display: flex; justify-content: space-between; align-items: center; }}
  .print-btn {{ background: #0f766e; color: #fff; border: 0; border-radius: 6px; padding: 8px 16px; font-size: 14px; font-weight: 600; cursor: pointer; }}
  .subject-head {{ border-bottom: 1.5px solid #18211d; padding-bottom: 8px; margin-bottom: 14px; }}
  h1 {{ margin: 0; font-size: 20px; }}
  .meta {{ margin-top: 4px; font-size: 12px; color: #52605a; }}
  .unit {{ margin-bottom: 14px; }}
  h2 {{ margin: 12px 0 8px; font-size: 15px; color: #0f766e; break-after: avoid; }}
  .lesson {{ border: 1px solid #dce2df; border-radius: 6px; margin-bottom: 10px; overflow: hidden; }}
  h3 {{ margin: 0; padding: 6px 10px; font-size: 13.5px; background: #f5f7f6; border-bottom: 1px solid #e5e9e7; break-after: avoid; }}
  ul {{ list-style: none; margin: 0; padding: 0; }}
  li {{ display: flex; align-items: flex-start; gap: 8px; padding: 7px 10px; border-bottom: 1px solid #eff2f0; font-size: 13px; break-inside: avoid; }}
  li:last-child {{ border-bottom: 0; }}
  li.done .item-main-text {{ color: #7a8681; text-decoration: line-through; }}
  .box {{ font-size: 15px; line-height: 1.25; color: #0f766e; flex-shrink: 0; }}
  .tag {{ font-size: 11px; font-weight: 600; padding: 1px 6px; border-radius: 4px; background: #eef2f0; color: #35524b; white-space: nowrap; flex-shrink: 0; margin-top: 1px; }}
  .txt {{ flex: 1; min-width: 0; }}
  .note {{ font-size: 11.5px; color: #66756e; margin-top: 2px; }}
  .detail-box {{ margin-top: 6px; padding: 7px 10px; background: #f8faf9; border: 1px solid #e5ebe8; border-radius: 5px; font-size: 12px; line-height: 1.55; color: #2b3833; }}
  .detail-sec {{ font-weight: 700; color: #0f766e; margin-top: 5px; font-size: 11.5px; }}
  .detail-sec:first-child {{ margin-top: 0; }}
  .detail-sec.is-warn {{ color: #b45309; }}
  .word-grid {{ display: flex; flex-wrap: wrap; gap: 4px 6px; margin: 4px 0 2px; }}
  .word-chip {{ display: inline-flex; align-items: baseline; gap: 4px; padding: 1px 6px; background: #fff; border: 1px solid #dfe6e3; border-radius: 4px; }}
  .word-chip b {{ font-weight: 600; color: #18211d; }}
  .word-chip em {{ font-style: normal; font-size: 11px; color: #52605a; font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }}
  .detail-bullet {{ padding-left: 10px; text-indent: -8px; margin-top: 2px; }}
  .detail-bullet::before {{ content: "· "; color: #84928b; }}
  .detail-k {{ font-weight: 600; color: #18211d; }}
  .detail-line {{ margin-top: 2px; }}
  .empty {{ color: #84928b; }}
  @media print {{
    body {{ padding: 0; background: #fff; font-size: 10pt; -webkit-print-color-adjust: exact; print-color-adjust: exact; }}
    .toolbar {{ display: none; }}
    .sheet {{ border: 0; padding: 0; max-width: none; }}
    .detail-box {{ font-size: 9pt; padding: 5px 8px; }}
    .word-chip {{ padding: 0.5px 5px; }}
    .word-chip em {{ font-size: 8.5pt; }}
  }}
</style>
</head>
<body>
  <div class="toolbar">
    <span style="font-size:13px;color:#52605a;">离线打印版清单 · 可直接打印或另存为 PDF</span>
    <button class="print-btn" onclick="window.print()">直接打印 / 存为 PDF</button>
  </div>
  <div class="sheet">{body}</div>
</body>
</html>"#,
        title = escape_html_str(&doc_title),
        body = body
    )
}

async fn export_checklist(
    State(state): State<AppState>,
    Query(q): Query<ExportQuery>,
) -> Response {
    let format = q.format.as_deref().unwrap_or("md").to_ascii_lowercase();
    let scope_all = q.scope.as_deref() == Some("all");
    let only_todo = q.filter.as_deref() == Some("todo");
    let include_detail = !matches!(
        q.include_detail.as_deref(),
        Some("0") | Some("false") | Some("no")
    );
    let subject_id = if scope_all { None } else { q.subject_id };

    let subjects = match state.db.export_bundle(subject_id, only_todo) {
        Ok(list) => list,
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };

    let base_name = if !scope_all && subjects.len() == 1 {
        sanitize_filename(&subjects[0].name)
    } else {
        "全科知识点".to_string()
    };
    let mode_tag = if only_todo { "-待复习" } else { "-复习清单" };

    let (ext, content_type, payload) = match format.as_str() {
        "html" => (
            "html",
            "text/html; charset=utf-8",
            render_export_html(&subjects, only_todo, include_detail),
        ),
        "csv" => (
            "csv",
            "text/csv; charset=utf-8",
            render_export_csv(&subjects, include_detail),
        ),
        _ => (
            "md",
            "text/markdown; charset=utf-8",
            render_export_markdown(&subjects, only_todo, include_detail),
        ),
    };

    let utf8_name = format!("{base_name}{mode_tag}.{ext}");
    let encoded_name = percent_encode_utf8(&utf8_name);
    let disposition = format!(
        "attachment; filename=\"study-check.{ext}\"; filename*=UTF-8''{encoded_name}"
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
        .body(Body::from(payload))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn serve_static(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    let (asset_path, file) = match PublicAssets::get(path) {
        Some(f) => (path, Some(f)),
        None if !path.contains('.') => ("index.html", PublicAssets::get("index.html")),
        None => (path, None),
    };

    match file {
        Some(content) => {
            let mime = mime_guess::from_path(asset_path).first_or_octet_stream();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime.as_ref())
                .header(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))
                .header("X-Content-Type-Options", "nosniff")
                .body(Body::from(content.data.into_owned()))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/bootstrap", get(get_bootstrap))
        .route("/api/export", get(export_checklist))
        .route("/api/items", post(create_item))
        .route("/api/items/{id}", put(update_item).delete(delete_item))
        .route("/api/items/{id}/toggle", patch(toggle_item))
        .route("/api/lessons", post(create_lesson))
        .route("/api/lessons/{id}", put(update_lesson).delete(delete_lesson))
        .route("/api/lessons/{id}/check-all", post(check_all_lesson))
        .route("/api/units", post(create_unit))
        .route("/api/units/{id}", put(update_unit).delete(delete_unit))
        .route("/api/subjects", post(create_subject))
        .route("/api/subjects/{id}", put(update_subject).delete(delete_subject))
        .route("/api/subjects/{id}/reset", post(reset_subject))
        .route("/api/subjects/{id}/outline", get(get_outline).put(put_outline))
        .fallback(serve_static)
        .with_state(state)
}
