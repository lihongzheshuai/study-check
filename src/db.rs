use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const SEED_JSON: &str = include_str!("../seed_dalian_grade7.json");

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

#[derive(Debug, Serialize, Clone)]
pub struct SubjectSummary {
    pub id: i64,
    pub name: String,
    pub version: String,
    pub icon: String,
    pub color: String,
    pub sort_order: i64,
    pub visible: i64,
    pub total_items: i64,
    pub checked_items: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct CheckItem {
    pub id: i64,
    pub lesson_id: i64,
    pub unit_id: i64,
    pub subject_id: i64,
    pub tag: String,
    pub content: String,
    pub note: String,
    pub checked: i64,
    pub review_count: i64,
    pub sort_order: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct LessonNode {
    pub id: i64,
    pub unit_id: i64,
    pub subject_id: i64,
    pub title: String,
    pub sort_order: i64,
    pub total_items: usize,
    pub checked_items: usize,
    pub items: Vec<CheckItem>,
}

#[derive(Debug, Serialize, Clone)]
pub struct UnitNode {
    pub id: i64,
    pub subject_id: i64,
    pub title: String,
    pub sort_order: i64,
    pub total_items: usize,
    pub checked_items: usize,
    pub lessons: Vec<LessonNode>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapResponse {
    pub subjects: Vec<SubjectSummary>,
    pub active_subject_id: Option<i64>,
    pub tree: Vec<UnitNode>,
}

#[derive(Debug, Serialize)]
pub struct ToggleResult {
    pub id: i64,
    pub checked: i64,
    pub review_count: i64,
}

#[derive(Debug, Clone)]
pub struct ExportSubject {
    pub name: String,
    pub version: String,
    pub total_items: usize,
    pub checked_items: usize,
    pub units: Vec<UnitNode>,
}

#[derive(Debug, Deserialize)]
struct SeedTemplate {
    name: String,
    #[serde(default)]
    items: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct SeedSubject {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default = "default_icon")]
    icon: String,
    #[serde(default = "default_color")]
    color: String,
    #[serde(default)]
    templates: Vec<SeedTemplate>,
    #[serde(default)]
    outline: String,
}

fn default_icon() -> String {
    "📘".to_string()
}

fn default_color() -> String {
    "blue".to_string()
}

#[derive(Clone)]
struct ExistingItemState {
    detail: String,
    note: String,
    checked: i64,
    starred: i64,
    review_count: i64,
}

pub fn parse_item_line(raw_line: &str) -> (String, String, String) {
    let trimmed = raw_line.trim();
    let stripped = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("• "))
        .unwrap_or(trimmed)
        .trim();

    let (tag, body) = if let Some(rest) = stripped.strip_prefix('[') {
        if let Some(end_idx) = rest.find(']') {
            let t = rest[..end_idx].trim();
            let after = rest[end_idx + 1..].trim();
            if !after.is_empty() {
                (
                    if t.is_empty() {
                        "要点".to_string()
                    } else {
                        t.to_string()
                    },
                    after,
                )
            } else {
                ("要点".to_string(), stripped)
            }
        } else {
            ("要点".to_string(), stripped)
        }
    } else {
        ("要点".to_string(), stripped)
    };

    if let Some(sep_idx) = body.find("||") {
        let content = body[..sep_idx].trim().to_string();
        let detail = body[sep_idx + 2..].trim().replace("\\n", "\n");
        (tag, content, detail)
    } else {
        (tag, body.trim().to_string(), String::new())
    }
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建数据库目录失败 ({}): {e}", parent.display()))?;
            }
        }

        let conn = Connection::open(path)
            .map_err(|e| format!("打开数据库失败 ({}): {e}", path.display()))?;

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("配置 SQLite 参数失败: {e}"))?;

        init_schema(&conn)?;
        init_seed_if_empty(&conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.conn
            .lock()
            .map_err(|_| "数据库锁已损坏".to_string())
    }

    pub fn bootstrap(&self, requested_subject_id: Option<i64>) -> Result<BootstrapResponse, String> {
        let conn = self.lock()?;

        let mut stmt = conn
            .prepare(
                "SELECT
                   s.id,
                   s.name,
                   COALESCE(s.version, ''),
                   COALESCE(s.icon, '📘'),
                   COALESCE(s.color, 'blue'),
                   COALESCE(s.sort_order, 0),
                   COALESCE(s.visible, 1),
                   COUNT(i.id) as total_items,
                   COALESCE(SUM(CASE WHEN i.checked = 1 THEN 1 ELSE 0 END), 0) as checked_items
                 FROM subjects s
                 LEFT JOIN check_items i ON s.id = i.subject_id
                 GROUP BY s.id
                 ORDER BY s.sort_order ASC, s.id ASC",
            )
            .map_err(|e| format!("查询学科列表失败: {e}"))?;

        let subjects = stmt
            .query_map([], |row| {
                Ok(SubjectSummary {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    version: row.get(2)?,
                    icon: row.get(3)?,
                    color: row.get(4)?,
                    sort_order: row.get(5)?,
                    visible: row.get(6)?,
                    total_items: row.get(7)?,
                    checked_items: row.get(8)?,
                })
            })
            .map_err(|e| format!("读取学科失败: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析学科失败: {e}"))?;

        let visible: Vec<&SubjectSummary> = subjects.iter().filter(|s| s.visible == 1).collect();
        let active_subject_id = requested_subject_id
            .and_then(|req_id| visible.iter().find(|s| s.id == req_id).map(|s| s.id))
            .or_else(|| visible.first().map(|s| s.id))
            .or_else(|| subjects.first().map(|s| s.id));

        let tree = match active_subject_id {
            Some(sid) => load_subject_tree(&conn, sid)?,
            None => Vec::new(),
        };

        Ok(BootstrapResponse {
            subjects,
            active_subject_id,
            tree,
        })
    }

    pub fn toggle_item(&self, item_id: i64, explicit_checked: Option<bool>) -> Result<Option<ToggleResult>, String> {
        let conn = self.lock()?;
        let row: Option<(i64, i64)> = conn
            .query_row(
                "SELECT COALESCE(checked, 0), COALESCE(review_count, 0) FROM check_items WHERE id = ?",
                params![item_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();

        let Some((cur_checked, cur_count)) = row else {
            return Ok(None);
        };

        let new_checked = match explicit_checked {
            Some(b) => if b { 1 } else { 0 },
            None => if cur_checked == 1 { 0 } else { 1 },
        };
        let new_count = if new_checked == 1 && cur_checked == 0 {
            cur_count + 1
        } else {
            cur_count
        };

        conn.execute(
            "UPDATE check_items
             SET checked = ?, review_count = ?, updated_at = datetime('now', 'localtime')
             WHERE id = ?",
            params![new_checked, new_count, item_id],
        )
        .map_err(|e| format!("更新勾选状态失败: {e}"))?;

        Ok(Some(ToggleResult {
            id: item_id,
            checked: new_checked,
            review_count: new_count,
        }))
    }

    pub fn check_all_lesson(&self, lesson_id: i64, checked: bool) -> Result<(), String> {
        let conn = self.lock()?;
        if checked {
            conn.execute(
                "UPDATE check_items
                 SET checked = 1,
                     review_count = CASE WHEN checked = 0 THEN COALESCE(review_count, 0) + 1 ELSE COALESCE(review_count, 0) END,
                     updated_at = datetime('now', 'localtime')
                 WHERE lesson_id = ?",
                params![lesson_id],
            )
            .map_err(|e| format!("全选本课失败: {e}"))?;
        } else {
            conn.execute(
                "UPDATE check_items
                 SET checked = 0, updated_at = datetime('now', 'localtime')
                 WHERE lesson_id = ?",
                params![lesson_id],
            )
            .map_err(|e| format!("取消本课勾选失败: {e}"))?;
        }
        Ok(())
    }

    pub fn reset_subject(&self, subject_id: i64) -> Result<bool, String> {
        let conn = self.lock()?;
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM subjects WHERE id = ?",
                params![subject_id],
                |r| r.get(0),
            )
            .map_err(|e| format!("查询学科失败: {e}"))?;
        if exists == 0 {
            return Ok(false);
        }
        conn.execute(
            "UPDATE check_items SET checked = 0, updated_at = datetime('now', 'localtime') WHERE subject_id = ?",
            params![subject_id],
        )
        .map_err(|e| format!("重置学科进度失败: {e}"))?;
        Ok(true)
    }

    pub fn create_subject(
        &self,
        name: &str,
        version: &str,
        icon: &str,
        outline: Option<&str>,
    ) -> Result<i64, String> {
        let mut conn = self.lock()?;
        let max_order: i64 = conn
            .query_row("SELECT COALESCE(MAX(sort_order), 0) FROM subjects", [], |r| r.get(0))
            .map_err(|e| format!("读取排序失败: {e}"))?;

        let clean_icon = if icon.trim().is_empty() { "📘" } else { icon.trim() };
        conn.execute(
            "INSERT INTO subjects (name, version, icon, color, sort_order, visible)
             VALUES (?, ?, ?, 'blue', ?, 1)",
            params![name.trim(), version.trim(), clean_icon, max_order + 10],
        )
        .map_err(|e| format!("新增学科失败: {e}"))?;
        let subject_id = conn.last_insert_rowid();

        if let Some(text) = outline {
            if !text.trim().is_empty() {
                sync_outline_tx(&mut conn, subject_id, text, true)?;
            }
        }
        Ok(subject_id)
    }

    pub fn update_subject(
        &self,
        subject_id: i64,
        name: Option<&str>,
        version: Option<&str>,
        icon: Option<&str>,
        visible: Option<bool>,
    ) -> Result<(), String> {
        let conn = self.lock()?;
        let name_val = name.map(|s| s.trim().to_string());
        let version_val = version.map(|s| s.trim().to_string());
        let icon_val = icon.map(|s| s.trim().to_string());
        let vis_val = visible.map(|b| if b { 1_i64 } else { 0_i64 });

        conn.execute(
            "UPDATE subjects SET
               name = COALESCE(?, name),
               version = COALESCE(?, version),
               icon = COALESCE(?, icon),
               visible = COALESCE(?, visible)
             WHERE id = ?",
            params![name_val, version_val, icon_val, vis_val, subject_id],
        )
        .map_err(|e| format!("更新学科失败: {e}"))?;
        Ok(())
    }

    pub fn delete_subject(&self, subject_id: i64) -> Result<(), String> {
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(|e| format!("开启事务失败: {e}"))?;
        tx.execute("DELETE FROM check_items WHERE subject_id = ?", params![subject_id])
            .map_err(|e| format!("删除检查项失败: {e}"))?;
        tx.execute("DELETE FROM lessons WHERE subject_id = ?", params![subject_id])
            .map_err(|e| format!("删除课文失败: {e}"))?;
        tx.execute("DELETE FROM units WHERE subject_id = ?", params![subject_id])
            .map_err(|e| format!("删除单元失败: {e}"))?;
        tx.execute("DELETE FROM subject_templates WHERE subject_id = ?", params![subject_id])
            .map_err(|e| format!("删除模板失败: {e}"))?;
        tx.execute("DELETE FROM subjects WHERE id = ?", params![subject_id])
            .map_err(|e| format!("删除学科失败: {e}"))?;
        tx.commit().map_err(|e| format!("提交删除事务失败: {e}"))?;
        Ok(())
    }

    pub fn export_outline(&self, subject_id: i64) -> Result<String, String> {
        let conn = self.lock()?;
        let tree = load_subject_tree_with_detail(&conn, subject_id)?;
        let mut lines = Vec::new();
        for u in tree {
            lines.push(format!("# {}", u.title));
            for l in u.lessons {
                lines.push(format!("## {}", l.title));
                for (it, detail) in l.items {
                    let tag = if it.tag.is_empty() { "要点" } else { &it.tag };
                    if detail.is_empty() {
                        lines.push(format!("- [{}] {}", tag, it.content));
                    } else {
                        let escaped = detail.replace("\r\n", "\\n").replace('\n', "\\n");
                        lines.push(format!("- [{}] {} || {}", tag, it.content, escaped));
                    }
                }
            }
            lines.push(String::new());
        }
        Ok(lines.join("\n").trim().to_string())
    }

    pub fn sync_outline(&self, subject_id: i64, outline: &str) -> Result<(), String> {
        let mut conn = self.lock()?;
        sync_outline_tx(&mut conn, subject_id, outline, false)
    }

    pub fn create_unit(&self, subject_id: i64, title: &str) -> Result<i64, String> {
        let conn = self.lock()?;
        let max_order: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) FROM units WHERE subject_id = ?",
                params![subject_id],
                |r| r.get(0),
            )
            .map_err(|e| format!("读取单元排序失败: {e}"))?;
        conn.execute(
            "INSERT INTO units (subject_id, title, sort_order) VALUES (?, ?, ?)",
            params![subject_id, title.trim(), max_order + 10],
        )
        .map_err(|e| format!("新增单元失败: {e}"))?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_unit(&self, unit_id: i64, title: &str) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE units SET title = ? WHERE id = ?",
            params![title.trim(), unit_id],
        )
        .map_err(|e| format!("更新单元名称失败: {e}"))?;
        Ok(())
    }

    pub fn delete_unit(&self, unit_id: i64) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM units WHERE id = ?", params![unit_id])
            .map_err(|e| format!("删除单元失败: {e}"))?;
        Ok(())
    }

    pub fn create_lesson(
        &self,
        unit_id: i64,
        title: &str,
        items: &[(String, String)],
    ) -> Result<Option<i64>, String> {
        let mut conn = self.lock()?;
        let subject_id: Option<i64> = conn
            .query_row(
                "SELECT subject_id FROM units WHERE id = ?",
                params![unit_id],
                |r| r.get(0),
            )
            .ok();

        let Some(subject_id) = subject_id else {
            return Ok(None);
        };

        let tx = conn.transaction().map_err(|e| format!("开启事务失败: {e}"))?;
        let max_order: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) FROM lessons WHERE unit_id = ?",
                params![unit_id],
                |r| r.get(0),
            )
            .map_err(|e| format!("读取课文排序失败: {e}"))?;

        tx.execute(
            "INSERT INTO lessons (unit_id, subject_id, title, sort_order) VALUES (?, ?, ?, ?)",
            params![unit_id, subject_id, title.trim(), max_order + 10],
        )
        .map_err(|e| format!("新增课文失败: {e}"))?;
        let lesson_id = tx.last_insert_rowid();

        let mut i_order = 0_i64;
        for (tag, content) in items {
            let clean_content = content.trim();
            if clean_content.is_empty() {
                continue;
            }
            let clean_tag = if tag.trim().is_empty() { "要点" } else { tag.trim() };
            i_order += 10;
            tx.execute(
                "INSERT INTO check_items (lesson_id, unit_id, subject_id, tag, content, sort_order)
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![lesson_id, unit_id, subject_id, clean_tag, clean_content, i_order],
            )
            .map_err(|e| format!("新增初始化知识点失败: {e}"))?;
        }

        tx.commit().map_err(|e| format!("提交新增课文事务失败: {e}"))?;
        Ok(Some(lesson_id))
    }

    pub fn update_lesson(&self, lesson_id: i64, title: &str) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE lessons SET title = ? WHERE id = ?",
            params![title.trim(), lesson_id],
        )
        .map_err(|e| format!("更新课文名称失败: {e}"))?;
        Ok(())
    }

    pub fn delete_lesson(&self, lesson_id: i64) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM lessons WHERE id = ?", params![lesson_id])
            .map_err(|e| format!("删除课文失败: {e}"))?;
        Ok(())
    }

    pub fn create_item(
        &self,
        lesson_id: i64,
        tag: &str,
        content: &str,
        note: &str,
    ) -> Result<Option<i64>, String> {
        let conn = self.lock()?;
        let parent: Option<(i64, i64)> = conn
            .query_row(
                "SELECT unit_id, subject_id FROM lessons WHERE id = ?",
                params![lesson_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();

        let Some((unit_id, subject_id)) = parent else {
            return Ok(None);
        };

        let max_order: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) FROM check_items WHERE lesson_id = ?",
                params![lesson_id],
                |r| r.get(0),
            )
            .map_err(|e| format!("读取知识点排序失败: {e}"))?;

        let clean_tag = if tag.trim().is_empty() { "要点" } else { tag.trim() };
        conn.execute(
            "INSERT INTO check_items (lesson_id, unit_id, subject_id, tag, content, note, sort_order)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                lesson_id,
                unit_id,
                subject_id,
                clean_tag,
                content.trim(),
                note.trim(),
                max_order + 10
            ],
        )
        .map_err(|e| format!("新增知识点失败: {e}"))?;

        Ok(Some(conn.last_insert_rowid()))
    }

    pub fn update_item(
        &self,
        item_id: i64,
        tag: Option<&str>,
        content: Option<&str>,
        note: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.lock()?;
        let tag_val = tag.map(|s| {
            let t = s.trim();
            if t.is_empty() { "要点".to_string() } else { t.to_string() }
        });
        let content_val = content.map(|s| s.trim().to_string());
        let note_val = note.map(|s| s.trim().to_string());

        conn.execute(
            "UPDATE check_items SET
               tag = COALESCE(?, tag),
               content = COALESCE(?, content),
               note = COALESCE(?, note),
               updated_at = datetime('now', 'localtime')
             WHERE id = ?",
            params![tag_val, content_val, note_val, item_id],
        )
        .map_err(|e| format!("更新知识点失败: {e}"))?;
        Ok(())
    }

    pub fn delete_item(&self, item_id: i64) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM check_items WHERE id = ?", params![item_id])
            .map_err(|e| format!("删除知识点失败: {e}"))?;
        Ok(())
    }

    pub fn export_bundle(
        &self,
        subject_id: Option<i64>,
        only_todo: bool,
    ) -> Result<Vec<ExportSubject>, String> {
        let conn = self.lock()?;
        let targets: Vec<(i64, String, String)> = match subject_id {
            Some(sid) => {
                let row = conn
                    .query_row(
                        "SELECT id, name, COALESCE(version, '') FROM subjects WHERE id = ?",
                        params![sid],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .ok();
                row.into_iter().collect()
            }
            None => {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, COALESCE(version, '')
                         FROM subjects
                         WHERE COALESCE(visible, 1) = 1
                         ORDER BY sort_order ASC, id ASC",
                    )
                    .map_err(|e| format!("查询导出学科失败: {e}"))?;
                let rows = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .map_err(|e| format!("读取导出学科失败: {e}"))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("解析导出学科失败: {e}"))?
            }
        };

        let mut out = Vec::new();
        for (sid, name, version) in targets {
            let mut units = load_subject_tree(&conn, sid)?;
            let total_items: usize = units.iter().map(|u| u.total_items).sum();
            let checked_items: usize = units.iter().map(|u| u.checked_items).sum();

            if only_todo {
                for u in &mut units {
                    for l in &mut u.lessons {
                        l.items.retain(|it| it.checked == 0);
                    }
                    u.lessons.retain(|l| !l.items.is_empty());
                }
                units.retain(|u| !u.lessons.is_empty());
            }

            out.push(ExportSubject {
                name,
                version,
                total_items,
                checked_items,
                units,
            });
        }
        Ok(out)
    }
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS subjects (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT NOT NULL,
           version TEXT DEFAULT '',
           icon TEXT DEFAULT '📘',
           color TEXT DEFAULT 'blue',
           sort_order INTEGER DEFAULT 0,
           visible INTEGER DEFAULT 1,
           created_at TEXT DEFAULT (datetime('now', 'localtime'))
         );

         CREATE TABLE IF NOT EXISTS subject_templates (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           subject_id INTEGER NOT NULL,
           name TEXT NOT NULL,
           items_json TEXT NOT NULL,
           sort_order INTEGER DEFAULT 0,
           FOREIGN KEY (subject_id) REFERENCES subjects(id) ON DELETE CASCADE
         );

         CREATE TABLE IF NOT EXISTS units (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           subject_id INTEGER NOT NULL,
           title TEXT NOT NULL,
           sort_order INTEGER DEFAULT 0,
           created_at TEXT DEFAULT (datetime('now', 'localtime')),
           FOREIGN KEY (subject_id) REFERENCES subjects(id) ON DELETE CASCADE
         );

         CREATE TABLE IF NOT EXISTS lessons (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           unit_id INTEGER NOT NULL,
           subject_id INTEGER NOT NULL,
           title TEXT NOT NULL,
           sort_order INTEGER DEFAULT 0,
           collapsed INTEGER DEFAULT 0,
           created_at TEXT DEFAULT (datetime('now', 'localtime')),
           FOREIGN KEY (unit_id) REFERENCES units(id) ON DELETE CASCADE,
           FOREIGN KEY (subject_id) REFERENCES subjects(id) ON DELETE CASCADE
         );

         CREATE TABLE IF NOT EXISTS check_items (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           lesson_id INTEGER NOT NULL,
           unit_id INTEGER NOT NULL,
           subject_id INTEGER NOT NULL,
           tag TEXT DEFAULT '要点',
           content TEXT NOT NULL,
           detail TEXT DEFAULT '',
           note TEXT DEFAULT '',
           checked INTEGER DEFAULT 0,
           starred INTEGER DEFAULT 0,
           review_count INTEGER DEFAULT 0,
           sort_order INTEGER DEFAULT 0,
           updated_at TEXT DEFAULT (datetime('now', 'localtime')),
           FOREIGN KEY (lesson_id) REFERENCES lessons(id) ON DELETE CASCADE,
           FOREIGN KEY (unit_id) REFERENCES units(id) ON DELETE CASCADE,
           FOREIGN KEY (subject_id) REFERENCES subjects(id) ON DELETE CASCADE
         );

         CREATE TABLE IF NOT EXISTS review_rounds (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           round_name TEXT NOT NULL,
           subject_name TEXT NOT NULL,
           total_items INTEGER DEFAULT 0,
           checked_items INTEGER DEFAULT 0,
           starred_items INTEGER DEFAULT 0,
           created_at TEXT DEFAULT (datetime('now', 'localtime'))
         );",
    )
    .map_err(|e| format!("初始化数据库表结构失败: {e}"))?;

    // 兼容旧版数据库：若缺少 detail 列则增量补充
    let mut stmt = conn
        .prepare("PRAGMA table_info(check_items)")
        .map_err(|e| format!("检查表结构失败: {e}"))?;
    let has_detail = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("读取表字段失败: {e}"))?
        .filter_map(Result::ok)
        .any(|name| name == "detail");
    if !has_detail {
        let _ = conn.execute("ALTER TABLE check_items ADD COLUMN detail TEXT DEFAULT ''", []);
    }

    Ok(())
}

fn init_seed_if_empty(conn: &Connection) -> Result<(), String> {
    let cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM subjects", [], |r| r.get(0))
        .map_err(|e| format!("检查数据库学科数量失败: {e}"))?;
    if cnt > 0 {
        return Ok(());
    }

    let seeds: Vec<SeedSubject> =
        serde_json::from_str(SEED_JSON).map_err(|e| format!("解析内置预置数据失败: {e}"))?;

    let mut s_order = 0_i64;
    for sub in seeds {
        s_order += 10;
        conn.execute(
            "INSERT INTO subjects (name, version, icon, color, sort_order, visible)
             VALUES (?, ?, ?, ?, ?, 1)",
            params![sub.name, sub.version, sub.icon, sub.color, s_order],
        )
        .map_err(|e| format!("写入预置学科失败: {e}"))?;
        let subject_id = conn.last_insert_rowid();

        let mut t_order = 0_i64;
        for tpl in sub.templates {
            t_order += 10;
            let items_json = serde_json::to_string(&tpl.items).unwrap_or_else(|_| "[]".to_string());
            conn.execute(
                "INSERT INTO subject_templates (subject_id, name, items_json, sort_order)
                 VALUES (?, ?, ?, ?)",
                params![subject_id, tpl.name, items_json, t_order],
            )
            .map_err(|e| format!("写入预置模板失败: {e}"))?;
        }

        if !sub.outline.trim().is_empty() {
            sync_outline_with_conn(conn, subject_id, &sub.outline, true)?;
        }
    }

    Ok(())
}

fn sync_outline_tx(
    conn: &mut Connection,
    subject_id: i64,
    outline_text: &str,
    replace_all: bool,
) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| format!("开启大纲同步事务失败: {e}"))?;
    sync_outline_with_conn(&tx, subject_id, outline_text, replace_all)?;
    tx.commit().map_err(|e| format!("提交大纲同步事务失败: {e}"))?;
    Ok(())
}

fn sync_outline_with_conn(
    conn: &Connection,
    subject_id: i64,
    outline_text: &str,
    replace_all: bool,
) -> Result<(), String> {
    let mut state_map: HashMap<String, ExistingItemState> = HashMap::new();
    if !replace_all {
        let mut stmt = conn
            .prepare(
                "SELECT l.title, i.content, COALESCE(i.detail, ''), COALESCE(i.note, ''),
                        COALESCE(i.checked, 0), COALESCE(i.starred, 0), COALESCE(i.review_count, 0)
                 FROM check_items i
                 JOIN lessons l ON i.lesson_id = l.id
                 WHERE i.subject_id = ?",
            )
            .map_err(|e| format!("读取已有进度失败: {e}"))?;

        let rows = stmt
            .query_map(params![subject_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    ExistingItemState {
                        detail: r.get(2)?,
                        note: r.get(3)?,
                        checked: r.get(4)?,
                        starred: r.get(5)?,
                        review_count: r.get(6)?,
                    },
                ))
            })
            .map_err(|e| format!("遍历已有进度失败: {e}"))?;

        for row in rows.flatten() {
            let (lesson_title, content, st) = row;
            let exact_key = format!("{lesson_title}||{content}");
            let any_key = format!("ANY||{content}");
            state_map.insert(exact_key, st.clone());
            state_map.entry(any_key).or_insert(st);
        }
    }

    conn.execute("DELETE FROM units WHERE subject_id = ?", params![subject_id])
        .map_err(|e| format!("清理旧单元失败: {e}"))?;

    let mut current_unit_id: Option<i64> = None;
    let mut current_lesson_id: Option<i64> = None;
    let mut current_lesson_title = String::new();
    let mut unit_order = 0_i64;
    let mut lesson_order = 0_i64;
    let mut item_order = 0_i64;

    for raw in outline_text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix("# ") {
            if line.starts_with("## ") {
                continue;
            }
            let unit_title = rest.trim();
            if unit_title.is_empty() {
                continue;
            }
            unit_order += 10;
            conn.execute(
                "INSERT INTO units (subject_id, title, sort_order) VALUES (?, ?, ?)",
                params![subject_id, unit_title, unit_order],
            )
            .map_err(|e| format!("写入单元失败: {e}"))?;
            current_unit_id = Some(conn.last_insert_rowid());
            current_lesson_id = None;
            current_lesson_title.clear();
            lesson_order = 0;
        } else if let Some(rest) = line.strip_prefix("## ") {
            let uid = match current_unit_id {
                Some(id) => id,
                None => {
                    unit_order += 10;
                    conn.execute(
                        "INSERT INTO units (subject_id, title, sort_order) VALUES (?, '默认单元', ?)",
                        params![subject_id, unit_order],
                    )
                    .map_err(|e| format!("写入默认单元失败: {e}"))?;
                    let id = conn.last_insert_rowid();
                    current_unit_id = Some(id);
                    id
                }
            };
            let title = rest.trim();
            current_lesson_title = if title.is_empty() {
                "未命名小节".to_string()
            } else {
                title.to_string()
            };
            lesson_order += 10;
            conn.execute(
                "INSERT INTO lessons (unit_id, subject_id, title, sort_order) VALUES (?, ?, ?, ?)",
                params![uid, subject_id, &current_lesson_title, lesson_order],
            )
            .map_err(|e| format!("写入课文失败: {e}"))?;
            current_lesson_id = Some(conn.last_insert_rowid());
            item_order = 0;
        } else if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("• ") {
            let uid = match current_unit_id {
                Some(id) => id,
                None => {
                    unit_order += 10;
                    conn.execute(
                        "INSERT INTO units (subject_id, title, sort_order) VALUES (?, '默认单元', ?)",
                        params![subject_id, unit_order],
                    )
                    .map_err(|e| format!("写入默认单元失败: {e}"))?;
                    let id = conn.last_insert_rowid();
                    current_unit_id = Some(id);
                    id
                }
            };
            let lid = match current_lesson_id {
                Some(id) => id,
                None => {
                    current_lesson_title = "知识点清单".to_string();
                    lesson_order += 10;
                    conn.execute(
                        "INSERT INTO lessons (unit_id, subject_id, title, sort_order) VALUES (?, ?, ?, ?)",
                        params![uid, subject_id, &current_lesson_title, lesson_order],
                    )
                    .map_err(|e| format!("写入默认小节失败: {e}"))?;
                    let id = conn.last_insert_rowid();
                    current_lesson_id = Some(id);
                    id
                }
            };

            let (tag, content, detail) = parse_item_line(line);
            if content.is_empty() {
                continue;
            }
            item_order += 10;

            let prev = if replace_all {
                None
            } else {
                let exact = format!("{current_lesson_title}||{content}");
                let any = format!("ANY||{content}");
                state_map.get(&exact).or_else(|| state_map.get(&any))
            };

            let final_detail = if !detail.is_empty() {
                detail
            } else {
                prev.map(|p| p.detail.clone()).unwrap_or_default()
            };

            conn.execute(
                "INSERT INTO check_items (lesson_id, unit_id, subject_id, tag, content, detail, note, checked, starred, review_count, sort_order)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    lid,
                    uid,
                    subject_id,
                    tag,
                    content,
                    final_detail,
                    prev.map(|p| p.note.as_str()).unwrap_or(""),
                    prev.map(|p| p.checked).unwrap_or(0),
                    prev.map(|p| p.starred).unwrap_or(0),
                    prev.map(|p| p.review_count).unwrap_or(0),
                    item_order
                ],
            )
            .map_err(|e| format!("写入知识点失败: {e}"))?;
        }
    }

    Ok(())
}

struct LessonWithDetail {
    title: String,
    items: Vec<(CheckItem, String)>,
}

struct UnitWithDetail {
    title: String,
    lessons: Vec<LessonWithDetail>,
}

fn load_subject_tree_with_detail(
    conn: &Connection,
    subject_id: i64,
) -> Result<Vec<UnitWithDetail>, String> {
    let units: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, title FROM units WHERE subject_id = ? ORDER BY sort_order ASC, id ASC")
            .map_err(|e| format!("查询单元失败: {e}"))?;
        let rows = stmt
            .query_map(params![subject_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| format!("读取单元失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析单元失败: {e}"))?
    };

    let lessons: Vec<(i64, i64, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, unit_id, title FROM lessons WHERE subject_id = ? ORDER BY sort_order ASC, id ASC")
            .map_err(|e| format!("查询课文失败: {e}"))?;
        let rows = stmt
            .query_map(params![subject_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| format!("读取课文失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析课文失败: {e}"))?
    };

    let mut items_by_lesson: HashMap<i64, Vec<(CheckItem, String)>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT id, lesson_id, unit_id, subject_id, COALESCE(tag, '要点'), content,
                        COALESCE(note, ''), COALESCE(checked, 0), COALESCE(review_count, 0),
                        COALESCE(sort_order, 0), COALESCE(detail, '')
                 FROM check_items
                 WHERE subject_id = ?
                 ORDER BY sort_order ASC, id ASC",
            )
            .map_err(|e| format!("查询知识点失败: {e}"))?;
        let rows = stmt
            .query_map(params![subject_id], |r| {
                let item = CheckItem {
                    id: r.get(0)?,
                    lesson_id: r.get(1)?,
                    unit_id: r.get(2)?,
                    subject_id: r.get(3)?,
                    tag: r.get(4)?,
                    content: r.get(5)?,
                    note: r.get(6)?,
                    checked: r.get(7)?,
                    review_count: r.get(8)?,
                    sort_order: r.get(9)?,
                };
                let detail: String = r.get(10)?;
                Ok((item, detail))
            })
            .map_err(|e| format!("读取知识点失败: {e}"))?;

        for row in rows {
            let (item, detail) = row.map_err(|e| format!("解析知识点失败: {e}"))?;
            items_by_lesson.entry(item.lesson_id).or_default().push((item, detail));
        }
    }

    let mut lessons_by_unit: HashMap<i64, Vec<LessonWithDetail>> = HashMap::new();
    for (lid, uid, title) in lessons {
        let items = items_by_lesson.remove(&lid).unwrap_or_default();
        lessons_by_unit
            .entry(uid)
            .or_default()
            .push(LessonWithDetail { title, items });
    }

    Ok(units
        .into_iter()
        .map(|(uid, title)| UnitWithDetail {
            title,
            lessons: lessons_by_unit.remove(&uid).unwrap_or_default(),
        })
        .collect())
}

fn load_subject_tree(conn: &Connection, subject_id: i64) -> Result<Vec<UnitNode>, String> {
    let units: Vec<(i64, String, i64)> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, title, COALESCE(sort_order, 0)
                 FROM units
                 WHERE subject_id = ?
                 ORDER BY sort_order ASC, id ASC",
            )
            .map_err(|e| format!("查询单元失败: {e}"))?;
        let rows = stmt
            .query_map(params![subject_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| format!("读取单元失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析单元失败: {e}"))?
    };

    let lessons: Vec<(i64, i64, String, i64)> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, unit_id, title, COALESCE(sort_order, 0)
                 FROM lessons
                 WHERE subject_id = ?
                 ORDER BY sort_order ASC, id ASC",
            )
            .map_err(|e| format!("查询课文失败: {e}"))?;
        let rows = stmt
            .query_map(params![subject_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| format!("读取课文失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析课文失败: {e}"))?
    };

    let mut items_by_lesson: HashMap<i64, Vec<CheckItem>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT id, lesson_id, unit_id, subject_id, COALESCE(tag, '要点'), content,
                        COALESCE(note, ''), COALESCE(checked, 0), COALESCE(review_count, 0),
                        COALESCE(sort_order, 0)
                 FROM check_items
                 WHERE subject_id = ?
                 ORDER BY sort_order ASC, id ASC",
            )
            .map_err(|e| format!("查询知识点失败: {e}"))?;
        let rows = stmt
            .query_map(params![subject_id], |r| {
                Ok(CheckItem {
                    id: r.get(0)?,
                    lesson_id: r.get(1)?,
                    unit_id: r.get(2)?,
                    subject_id: r.get(3)?,
                    tag: r.get(4)?,
                    content: r.get(5)?,
                    note: r.get(6)?,
                    checked: r.get(7)?,
                    review_count: r.get(8)?,
                    sort_order: r.get(9)?,
                })
            })
            .map_err(|e| format!("读取知识点失败: {e}"))?;

        for row in rows {
            let item = row.map_err(|e| format!("解析知识点失败: {e}"))?;
            items_by_lesson.entry(item.lesson_id).or_default().push(item);
        }
    }

    let mut lessons_by_unit: HashMap<i64, Vec<LessonNode>> = HashMap::new();
    for (lid, uid, title, sort_order) in lessons {
        let items = items_by_lesson.remove(&lid).unwrap_or_default();
        let total_items = items.len();
        let checked_items = items.iter().filter(|x| x.checked == 1).count();
        lessons_by_unit.entry(uid).or_default().push(LessonNode {
            id: lid,
            unit_id: uid,
            subject_id,
            title,
            sort_order,
            total_items,
            checked_items,
            items,
        });
    }

    Ok(units
        .into_iter()
        .map(|(uid, title, sort_order)| {
            let u_lessons = lessons_by_unit.remove(&uid).unwrap_or_default();
            let total_items: usize = u_lessons.iter().map(|l| l.total_items).sum();
            let checked_items: usize = u_lessons.iter().map(|l| l.checked_items).sum();
            UnitNode {
                id: uid,
                subject_id,
                title,
                sort_order,
                total_items,
                checked_items,
                lessons: u_lessons,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db_path(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("study_check_test_{tag}_{nanos}.db"))
    }

    #[test]
    fn seeds_fresh_db_and_supports_full_crud() {
        let p = temp_db_path("crud");
        let db = Db::open(&p).expect("open fresh db");

        let boot = db.bootstrap(None).expect("bootstrap");
        assert_eq!(boot.subjects.len(), 8);
        let total: i64 = boot.subjects.iter().map(|s| s.total_items).sum();
        assert_eq!(total, 228);

        let sid = boot.active_subject_id.unwrap();
        let bundle_all = db.export_bundle(Some(sid), false).expect("export bundle");
        assert_eq!(bundle_all.len(), 1);
        assert_eq!(bundle_all[0].total_items, 68);
        let uid = db.create_unit(sid, "测试单元").expect("create unit");
        let lid = db
            .create_lesson(
                uid,
                "第1课 测试",
                &[
                    ("字词".into(), "重点字词".into()),
                    ("文学常识".into(), "作家常识".into()),
                    ("背诵".into(), "全文背诵".into()),
                ],
            )
            .expect("create lesson")
            .unwrap();
        let iid = db
            .create_item(lid, "背诵", "补充背诵句", "易错字")
            .expect("create item")
            .unwrap();

        let toggled = db.toggle_item(iid, Some(true)).expect("toggle").unwrap();
        assert_eq!(toggled.checked, 1);

        let outline = db.export_outline(sid).expect("export outline");
        assert!(outline.contains("补充背诵句"));

        // Re-sync outline preserves checked status
        db.sync_outline(sid, &outline).expect("sync outline");
        let boot2 = db.bootstrap(Some(sid)).expect("bootstrap2");
        let preserved = boot2
            .tree
            .iter()
            .flat_map(|u| u.lessons.iter())
            .flat_map(|l| l.items.iter())
            .find(|i| i.content == "补充背诵句")
            .expect("preserved item");
        assert_eq!(preserved.checked, 1);
        assert_eq!(preserved.note, "易错字");

        db.delete_unit(uid).expect("cleanup unit");
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_extension("db-wal"));
        let _ = std::fs::remove_file(p.with_extension("db-shm"));
    }
}
