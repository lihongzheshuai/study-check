/**
 * 大连初中全科复习防漏清单系统 (study.coderli.com) - 后端服务
 * 架构原则：
 * 1. 100% 数据库驱动（SQLite WAL 模式），无任何写死在程序里的学科或知识点。
 * 2. 预置的大连七年级全科教材清单通过与前端“大纲文本导入/同步”完全相同的引擎写入数据库，
 *    支持后续在网页端可视化增删改、模板套用、排序、以及大纲 Markdown 双向导入导出。
 */
const express = require('express');
const path = require('path');
const fs = require('fs');
const crypto = require('crypto');
const Database = require('better-sqlite3');

const app = express();
const PORT = process.env.PORT || 8690;
const HOST = '127.0.0.1';
const configPath = path.join(__dirname, 'config.json');

/**
 * 动态读取配置文件 config.json 中的访问密码
 * 修改 config.json 后无需改动代码即可实时生效
 */
function getAuthConfig() {
  try {
    const raw = fs.readFileSync(configPath, 'utf-8');
    const parsed = JSON.parse(raw);
    return {
      accessPassword: String(parsed.access_password || '').trim(),
      sessionSalt: String(parsed.session_salt || 'study-check-default-salt')
    };
  } catch (e) {
    return { accessPassword: '', sessionSalt: 'study-check-default-salt' };
  }
}

function getValidAuthToken() {
  const { accessPassword, sessionSalt } = getAuthConfig();
  return crypto.createHmac('sha256', sessionSalt).update(accessPassword).digest('hex');
}

// 确保数据目录存在
const dataDir = path.join(__dirname, 'data');
if (!fs.existsSync(dataDir)) {
  fs.mkdirSync(dataDir, { recursive: true });
}

const dbPath = path.join(dataDir, 'study_check.db');
const db = new Database(dbPath);
db.pragma('journal_mode = WAL');
db.pragma('foreign_keys = ON');

// ==========================================
// 1. 初始化数据库表结构（四级标准关系表 + 模板表 + 轮次归档表）
// ==========================================
db.exec(`
  CREATE TABLE IF NOT EXISTS subjects (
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
  );
`);

// 非破坏性增量迁移：确保旧数据库补充 detail 字段（存放教材原文定义、定理内容、真题题干与标准答案对照）
try {
  const cols = db.prepare('PRAGMA table_info(check_items)').all().map(c => c.name);
  if (!cols.includes('detail')) {
    db.exec(`ALTER TABLE check_items ADD COLUMN detail TEXT DEFAULT ''`);
  }
} catch (e) {
  console.error('[Migrate] check_items detail column check error:', e);
}

/**
 * 标准分类排序权重：严格按照「1.概念 -> 2.定理/推理 -> 3.易错点 -> 4.真题 -> 5.其他」顺序排列
 */
function getTagSortPriority(tag) {
  const t = String(tag || '').trim();
  if (t.includes('概念') || t.includes('定义') || t.includes('字词') || t.includes('常识')) return 1;
  if (t.includes('定理') || t.includes('推理') || t.includes('法则') || t.includes('性质') || t.includes('公式') || t.includes('公理') || t.includes('原文') || t.includes('背默') || t.includes('句译')) return 2;
  if (t.includes('易错') || t.includes('陷阱') || t.includes('排雷') || t.includes('手法') || t.includes('辨析')) {
    if (t.includes('真题')) return 4;
    return 3;
  }
  if (t.includes('真题') || t.includes('题型') || t.includes('模型') || t.includes('压轴') || t.includes('统考')) return 4;
  return 5;
}

// ==========================================
// 2. 通用大纲解析与导出引擎（预置数据与用户批量维护共用同一套逻辑）
// ==========================================

/**
 * 解析检查项文本中的 [标签] 内容
 * 例如: "- [字音字形] 重点字词听写：..." -> { tag: "字音字形", content: "重点字词听写：..." }
 */
function parseItemLine(rawLine) {
  let text = rawLine.replace(/^[-*•]\s*/, '').trim();
  let tag = '复习点';
  const match = text.match(/^\[([^\]]+)\]\s*(.+)$/);
  if (match) {
    tag = match[1].trim();
    text = match[2].trim();
  }
  const sepIdx = text.indexOf('||');
  if (sepIdx !== -1) {
    const content = text.slice(0, sepIdx).trim();
    const detail = text.slice(sepIdx + 2).trim().replace(/\\n/g, '\n');
    return { tag, content, detail };
  }
  return { tag, content: text, detail: '' };
}

/**
 * 将结构化大纲文本同步到指定学科的数据库树中
 * 支持保留已有条目的打钩(checked)、星标(starred)、笔记(note)、详情(detail)与复习次数(review_count)
 */
const syncOutlineToSubject = db.transaction((subjectId, outlineText, replaceAll = false) => {
  // 读取当前学科已有的状态字典，用于在合并更新时不丢失打钩进度
  const existingItems = db.prepare(`
    SELECT u.title as unit_title, l.title as lesson_title, i.tag, i.content, i.detail, i.note, i.checked, i.starred, i.review_count
    FROM check_items i
    JOIN lessons l ON i.lesson_id = l.id
    JOIN units u ON i.unit_id = u.id
    WHERE i.subject_id = ?
  `).all(subjectId);

  const stateMap = new Map();
  for (const row of existingItems) {
    const exactKey = `${row.lesson_title}||${row.content}`;
    const contentOnlyKey = `ANY||${row.content}`;
    stateMap.set(exactKey, row);
    if (!stateMap.has(contentOnlyKey)) {
      stateMap.set(contentOnlyKey, row);
    }
  }

  // 清空当前学科下的旧树节点并按新大纲重建（自动恢复匹配的打钩与星标状态）
  db.prepare('DELETE FROM units WHERE subject_id = ?').run(subjectId);

  const insertUnit = db.prepare('INSERT INTO units (subject_id, title, sort_order) VALUES (?, ?, ?)');
  const insertLesson = db.prepare('INSERT INTO lessons (unit_id, subject_id, title, sort_order) VALUES (?, ?, ?, ?)');
  const insertItem = db.prepare(`
    INSERT INTO check_items (lesson_id, unit_id, subject_id, tag, content, detail, note, checked, starred, review_count, sort_order)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
  `);

  const lines = (outlineText || '').split(/\r?\n/);
  let currentUnitId = null;
  let currentUnitTitle = '';
  let currentLessonId = null;
  let currentLessonTitle = '';
  let unitOrder = 0;
  let lessonOrder = 0;
  let itemOrder = 0;

  for (const raw of lines) {
    const line = raw.trim();
    if (!line) continue;

    if (line.startsWith('# ') && !line.startsWith('## ')) {
      currentUnitTitle = line.replace(/^#\s+/, '').trim();
      unitOrder += 10;
      const info = insertUnit.run(subjectId, currentUnitTitle, unitOrder);
      currentUnitId = info.lastInsertRowid;
      currentLessonId = null;
      lessonOrder = 0;
    } else if (line.startsWith('## ')) {
      if (!currentUnitId) {
        currentUnitTitle = '默认单元';
        unitOrder += 10;
        currentUnitId = insertUnit.run(subjectId, currentUnitTitle, unitOrder).lastInsertRowid;
      }
      currentLessonTitle = line.replace(/^##\s+/, '').trim();
      lessonOrder += 10;
      const info = insertLesson.run(currentUnitId, subjectId, currentLessonTitle, lessonOrder);
      currentLessonId = info.lastInsertRowid;
      itemOrder = 0;
    } else if (line.startsWith('- ') || line.startsWith('* ') || line.startsWith('• ')) {
      if (!currentUnitId) {
        currentUnitTitle = '默认单元';
        unitOrder += 10;
        currentUnitId = insertUnit.run(subjectId, currentUnitTitle, unitOrder).lastInsertRowid;
      }
      if (!currentLessonId) {
        currentLessonTitle = '核心知识点清单';
        lessonOrder += 10;
        currentLessonId = insertLesson.run(currentUnitId, subjectId, currentLessonTitle, lessonOrder).lastInsertRowid;
      }
      const { tag, content, detail } = parseItemLine(line);
      itemOrder += 10;
      const prev = !replaceAll
        ? (stateMap.get(`${currentLessonTitle}||${content}`) || stateMap.get(`ANY||${content}`))
        : null;
      insertItem.run(
        currentLessonId,
        currentUnitId,
        subjectId,
        tag,
        content,
        detail || (prev ? prev.detail || '' : ''),
        prev ? prev.note : '',
        prev ? prev.checked : 0,
        prev ? prev.starred : 0,
        prev ? prev.review_count : 0,
        itemOrder
      );
    }
  }
});

/**
 * 将某个学科在数据库中的树导出为标准 Markdown 大纲文本
 */
function exportSubjectToOutline(subjectId) {
  const units = db.prepare('SELECT * FROM units WHERE subject_id = ? ORDER BY sort_order ASC, id ASC').all(subjectId);
  const lessons = db.prepare('SELECT * FROM lessons WHERE subject_id = ? ORDER BY sort_order ASC, id ASC').all(subjectId);
  const items = db.prepare('SELECT * FROM check_items WHERE subject_id = ? ORDER BY sort_order ASC, id ASC').all(subjectId);

  const lessonsByUnit = new Map();
  for (const l of lessons) {
    if (!lessonsByUnit.has(l.unit_id)) lessonsByUnit.set(l.unit_id, []);
    lessonsByUnit.get(l.unit_id).push(l);
  }

  const itemsByLesson = new Map();
  for (const it of items) {
    if (!itemsByLesson.has(it.lesson_id)) itemsByLesson.set(it.lesson_id, []);
    itemsByLesson.get(it.lesson_id).push(it);
  }

  const outLines = [];
  for (const u of units) {
    outLines.push(`# ${u.title}`);
    const uLessons = lessonsByUnit.get(u.id) || [];
    for (const l of uLessons) {
      outLines.push(`## ${l.title}`);
      const lItems = (itemsByLesson.get(l.id) || []).slice().sort((a, b) => {
        const pa = getTagSortPriority(a.tag);
        const pb = getTagSortPriority(b.tag);
        if (pa !== pb) return pa - pb;
        return (a.sort_order - b.sort_order) || (a.id - b.id);
      });
      for (const it of lItems) {
        const detailPart = it.detail ? ` || ${String(it.detail).replace(/\r?\n/g, '\\n')}` : '';
        outLines.push(`- [${it.tag || '要点'}] ${it.content}${detailPart}`);
      }
    }
    outLines.push('');
  }
  return outLines.join('\n').trim();
}

// ==========================================
// 3. 首次启动：若数据库为空，使用通用导入引擎导入 seed_dalian_grade7.json
// ==========================================
function initSeedIfNeeded() {
  const countRow = db.prepare('SELECT COUNT(*) as cnt FROM subjects').get();
  if (countRow.cnt > 0) return;

  const seedFile = path.join(__dirname, 'seed_dalian_grade7.json');
  if (!fs.existsSync(seedFile)) return;

  console.log('[Init] 正在通过通用大纲引擎初始化大连七年级全科教材清单...');
  const seedData = JSON.parse(fs.readFileSync(seedFile, 'utf-8'));

  const insertSubject = db.prepare(`
    INSERT INTO subjects (name, version, icon, color, sort_order, visible)
    VALUES (?, ?, ?, ?, ?, 1)
  `);
  const insertTemplate = db.prepare(`
    INSERT INTO subject_templates (subject_id, name, items_json, sort_order)
    VALUES (?, ?, ?, ?)
  `);

  let sOrder = 0;
  for (const sub of seedData) {
    sOrder += 10;
    const info = insertSubject.run(sub.name, sub.version || '', sub.icon || '📘', sub.color || 'blue', sOrder);
    const subjectId = info.lastInsertRowid;

    if (Array.isArray(sub.templates)) {
      let tOrder = 0;
      for (const tpl of sub.templates) {
        tOrder += 10;
        insertTemplate.run(subjectId, tpl.name, JSON.stringify(tpl.items || []), tOrder);
      }
    }

    if (sub.outline) {
      syncOutlineToSubject(subjectId, sub.outline, true);
    }
  }
  console.log('[Init] 初始化完成！所有学科、单元、课文、检查项与模板已写入 SQLite。');
}

initSeedIfNeeded();

// ==========================================
// 4. 中间件与安全防护（防接口裸调与爬虫扫描）
// ==========================================
app.disable('x-powered-by');
app.use(express.json({ limit: '2mb' }));

// 禁止 CDN 缓存动态页面与 API 响应（防止 Cloudflare Cache Everything 规则缓存接口数据）
app.use((req, res, next) => {
  res.set('Cache-Control', 'private, no-store, no-cache, must-revalidate, max-age=0');
  res.set('CDN-Cache-Control', 'no-store');
  res.set('Cloudflare-CDN-Cache-Control', 'no-store');
  res.set('Pragma', 'no-cache');
  res.set('Expires', '0');
  next();
});

// 静态前端资源
app.use(express.static(path.join(__dirname, 'public'), { etag: false, lastModified: false, maxAge: 0 }));

// API 安全校验：必须携带前端专属请求头 X-Requested-With: Study-Check-Client
app.use('/api', (req, res, next) => {
  const clientHeader = req.get('X-Requested-With');
  if (clientHeader !== 'Study-Check-Client') {
    return res.status(403).json({ error: 'Forbidden: Direct API access is not allowed.' });
  }
  next();
});

// 登录防爆破限流记录 (IP -> { count, resetAt })
const loginAttempts = new Map();

// 密码登录验证接口
app.post('/api/auth/login', (req, res) => {
  const clientIp = req.get('X-Real-IP') || req.ip || 'unknown';
  const now = Date.now();
  const record = loginAttempts.get(clientIp);
  if (record && now < record.resetAt && record.count >= 10) {
    return res.status(429).json({ error: '密码尝试次数过多，请 15 分钟后再试' });
  }

  const inputPwd = String((req.body && req.body.password) || '').trim();
  const { accessPassword } = getAuthConfig();

  if (!accessPassword || inputPwd !== accessPassword) {
    const cur = record && now < record.resetAt ? record : { count: 0, resetAt: now + 15 * 60 * 1000 };
    cur.count += 1;
    loginAttempts.set(clientIp, cur);
    return res.status(401).json({ error: '访问密码不正确，请重新输入' });
  }

  loginAttempts.delete(clientIp);
  return res.json({ ok: true, token: getValidAuthToken() });
});

// 全局访问密码鉴权中间件（保护除 /api/auth/login 以外的所有数据与维护接口）
app.use('/api', (req, res, next) => {
  if (req.path === '/auth/login') return next();
  const clientToken = req.get('X-Auth-Token') || '';
  const validToken = getValidAuthToken();
  if (!clientToken || clientToken !== validToken) {
    return res.status(401).json({ error: '请先输入访问密码解锁' });
  }
  next();
});

// ==========================================
// 5. 核心查询与统计接口
// ==========================================

/**
 * 获取全部学科概览统计 + 指定学科（或默认第一个可见学科）的完整四级复习树
 */
app.get('/api/bootstrap', (req, res) => {
  const requestedSubjectId = req.query.subject_id ? Number(req.query.subject_id) : null;

  // 获取所有学科及每个学科的完成进度统计
  const subjects = db.prepare(`
    SELECT 
      s.*,
      COUNT(i.id) as total_items,
      SUM(CASE WHEN i.checked = 1 THEN 1 ELSE 0 END) as checked_items,
      SUM(CASE WHEN i.starred = 1 THEN 1 ELSE 0 END) as starred_items
    FROM subjects s
    LEFT JOIN check_items i ON s.id = i.subject_id
    GROUP BY s.id
    ORDER BY s.sort_order ASC, s.id ASC
  `).all().map(s => ({
    ...s,
    total_items: s.total_items || 0,
    checked_items: s.checked_items || 0,
    starred_items: s.starred_items || 0
  }));

  const visibleSubjects = subjects.filter(s => s.visible === 1);
  const activeSubject = visibleSubjects.find(s => s.id === requestedSubjectId)
    || visibleSubjects[0]
    || subjects[0]
    || null;

  let tree = [];
  let templates = [];
  if (activeSubject) {
    tree = getSubjectTree(activeSubject.id);
    templates = db.prepare('SELECT * FROM subject_templates WHERE subject_id = ? ORDER BY sort_order ASC, id ASC')
      .all(activeSubject.id)
      .map(t => ({ ...t, items: JSON.parse(t.items_json || '[]') }));
  }

  const rounds = db.prepare('SELECT * FROM review_rounds ORDER BY id DESC LIMIT 20').all();

  res.json({
    subjects,
    activeSubjectId: activeSubject ? activeSubject.id : null,
    tree,
    templates,
    rounds
  });
});

function getSubjectTree(subjectId) {
  const units = db.prepare('SELECT * FROM units WHERE subject_id = ? ORDER BY sort_order ASC, id ASC').all(subjectId);
  const lessons = db.prepare('SELECT * FROM lessons WHERE subject_id = ? ORDER BY sort_order ASC, id ASC').all(subjectId);
  const items = db.prepare('SELECT * FROM check_items WHERE subject_id = ? ORDER BY sort_order ASC, id ASC').all(subjectId);

  const itemsByLesson = new Map();
  for (const it of items) {
    if (!itemsByLesson.has(it.lesson_id)) itemsByLesson.set(it.lesson_id, []);
    itemsByLesson.get(it.lesson_id).push(it);
  }

  const lessonsByUnit = new Map();
  for (const l of lessons) {
    const lItems = (itemsByLesson.get(l.id) || []).slice().sort((a, b) => {
      const pa = getTagSortPriority(a.tag);
      const pb = getTagSortPriority(b.tag);
      if (pa !== pb) return pa - pb;
      return (a.sort_order - b.sort_order) || (a.id - b.id);
    });
    const checkedCount = lItems.filter(x => x.checked === 1).length;
    const starredCount = lItems.filter(x => x.starred === 1).length;
    const enrichedLesson = {
      ...l,
      total_items: lItems.length,
      checked_items: checkedCount,
      starred_items: starredCount,
      items: lItems
    };
    if (!lessonsByUnit.has(l.unit_id)) lessonsByUnit.set(l.unit_id, []);
    lessonsByUnit.get(l.unit_id).push(enrichedLesson);
  }

  return units.map(u => {
    const uLessons = lessonsByUnit.get(u.id) || [];
    const totalItems = uLessons.reduce((acc, l) => acc + l.total_items, 0);
    const checkedItems = uLessons.reduce((acc, l) => acc + l.checked_items, 0);
    const starredItems = uLessons.reduce((acc, l) => acc + l.starred_items, 0);
    return {
      ...u,
      total_items: totalItems,
      checked_items: checkedItems,
      starred_items: starredItems,
      lessons: uLessons
    };
  });
}

// ==========================================
// 6. 打钩 / 标星 / 笔记 高频交互接口
// ==========================================

/**
 * 切换单个检查项的打钩状态或星标状态
 */
app.patch('/api/items/:id/toggle', (req, res) => {
  const itemId = Number(req.params.id);
  const { field } = req.body; // 'checked' | 'starred'
  const item = db.prepare('SELECT * FROM check_items WHERE id = ?').get(itemId);
  if (!item) return res.status(404).json({ error: '条目不存在' });

  if (field === 'starred') {
    const newStarred = item.starred === 1 ? 0 : 1;
    db.prepare(`UPDATE check_items SET starred = ?, updated_at = datetime('now', 'localtime') WHERE id = ?`)
      .run(newStarred, itemId);
    return res.json({ id: itemId, checked: item.checked, starred: newStarred, review_count: item.review_count });
  } else {
    const newChecked = item.checked === 1 ? 0 : 1;
    const newCount = newChecked === 1 ? (item.review_count || 0) + 1 : item.review_count;
    db.prepare(`UPDATE check_items SET checked = ?, review_count = ?, updated_at = datetime('now', 'localtime') WHERE id = ?`)
      .run(newChecked, newCount, itemId);
    return res.json({ id: itemId, checked: newChecked, starred: item.starred, review_count: newCount });
  }
});

/**
 * 整课一键全选过关 / 取消全选
 */
app.post('/api/lessons/:id/check-all', (req, res) => {
  const lessonId = Number(req.params.id);
  const { checked } = req.body;
  const val = checked ? 1 : 0;
  if (val === 1) {
    db.prepare(`
      UPDATE check_items 
      SET checked = 1, review_count = CASE WHEN checked = 0 THEN review_count + 1 ELSE review_count END, updated_at = datetime('now', 'localtime')
      WHERE lesson_id = ?
    `).run(lessonId);
  } else {
    db.prepare(`
      UPDATE check_items SET checked = 0, updated_at = datetime('now', 'localtime') WHERE lesson_id = ?
    `).run(lessonId);
  }
  res.json({ ok: true });
});

// ==========================================
// 7. 个人维护知识点清单 CRUD 接口（四级全动态维护）
// ==========================================

// --- 学科级维护 ---
app.post('/api/subjects', (req, res) => {
  const { name, version, icon, color, outline } = req.body;
  if (!name || !name.trim()) return res.status(400).json({ error: '请输入学科名称' });
  const maxOrder = db.prepare('SELECT COALESCE(MAX(sort_order), 0) as m FROM subjects').get().m;
  const info = db.prepare(`
    INSERT INTO subjects (name, version, icon, color, sort_order, visible)
    VALUES (?, ?, ?, ?, ?, 1)
  `).run(name.trim(), (version || '').trim(), icon || '📘', color || 'blue', maxOrder + 10);

  const subjectId = info.lastInsertRowid;
  // 默认创建一个通用模板
  db.prepare(`
    INSERT INTO subject_templates (subject_id, name, items_json, sort_order)
    VALUES (?, '通用小节复习模板', ?, 10)
  `).run(subjectId, JSON.stringify([
    '[核心概念] 课本基础定义与核心概念梳理',
    '[重点背记] 必背结论、公式或重点段落默写',
    '[易错复盘] 练习册与试卷常见错题重做过关'
  ]));

  if (outline && outline.trim()) {
    syncOutlineToSubject(subjectId, outline, true);
  } else {
    syncOutlineToSubject(subjectId, `# 第一单元\n## 第1节 核心知识点\n- [重点背记] 完成本节核心概念梳理与背诵`, true);
  }
  res.json({ ok: true, subjectId });
});

app.put('/api/subjects/:id', (req, res) => {
  const subjectId = Number(req.params.id);
  const { name, version, icon, color, visible } = req.body;
  db.prepare(`
    UPDATE subjects SET 
      name = COALESCE(?, name),
      version = COALESCE(?, version),
      icon = COALESCE(?, icon),
      color = COALESCE(?, color),
      visible = COALESCE(?, visible)
    WHERE id = ?
  `).run(
    name !== undefined ? String(name).trim() : null,
    version !== undefined ? String(version).trim() : null,
    icon !== undefined ? String(icon).trim() : null,
    color !== undefined ? String(color).trim() : null,
    visible !== undefined ? (visible ? 1 : 0) : null,
    subjectId
  );
  res.json({ ok: true });
});

const deleteSubjectTx = db.transaction((subjectId) => {
  db.prepare('DELETE FROM check_items WHERE subject_id = ?').run(subjectId);
  db.prepare('DELETE FROM lessons WHERE subject_id = ?').run(subjectId);
  db.prepare('DELETE FROM units WHERE subject_id = ?').run(subjectId);
  db.prepare('DELETE FROM subject_templates WHERE subject_id = ?').run(subjectId);
  db.prepare('DELETE FROM subjects WHERE id = ?').run(subjectId);
});

app.delete('/api/subjects/:id', (req, res) => {
  const subjectId = Number(req.params.id);
  deleteSubjectTx(subjectId);
  res.json({ ok: true });
});

// --- 学科大纲文本双向导入/导出 ---
app.get('/api/subjects/:id/outline', (req, res) => {
  const subjectId = Number(req.params.id);
  const outline = exportSubjectToOutline(subjectId);
  res.json({ outline });
});

app.put('/api/subjects/:id/outline', (req, res) => {
  const subjectId = Number(req.params.id);
  const { outline } = req.body;
  if (typeof outline !== 'string') return res.status(400).json({ error: '大纲内容格式错误' });
  syncOutlineToSubject(subjectId, outline, false);
  res.json({ ok: true });
});

// --- 单元级维护 ---
app.post('/api/units', (req, res) => {
  const { subject_id, title } = req.body;
  if (!subject_id || !title || !title.trim()) return res.status(400).json({ error: '单元名称不能为空' });
  const maxOrder = db.prepare('SELECT COALESCE(MAX(sort_order), 0) as m FROM units WHERE subject_id = ?').get(subject_id).m;
  const info = db.prepare('INSERT INTO units (subject_id, title, sort_order) VALUES (?, ?, ?)')
    .run(subject_id, title.trim(), maxOrder + 10);
  res.json({ ok: true, id: info.lastInsertRowid });
});

app.put('/api/units/:id', (req, res) => {
  const unitId = Number(req.params.id);
  const { title } = req.body;
  if (!title || !title.trim()) return res.status(400).json({ error: '单元名称不能为空' });
  db.prepare('UPDATE units SET title = ? WHERE id = ?').run(title.trim(), unitId);
  res.json({ ok: true });
});

app.delete('/api/units/:id', (req, res) => {
  const unitId = Number(req.params.id);
  db.prepare('DELETE FROM units WHERE id = ?').run(unitId);
  res.json({ ok: true });
});

// --- 课文/小节级维护（支持一键套用学科模板生成子检查项！） ---
app.post('/api/lessons', (req, res) => {
  const { unit_id, title, template_id, custom_items } = req.body;
  const unit = db.prepare('SELECT * FROM units WHERE id = ?').get(unit_id);
  if (!unit) return res.status(404).json({ error: '所属单元不存在' });
  if (!title || !title.trim()) return res.status(400).json({ error: '课文/小节名称不能为空' });

  const maxOrder = db.prepare('SELECT COALESCE(MAX(sort_order), 0) as m FROM lessons WHERE unit_id = ?').get(unit_id).m;
  const info = db.prepare('INSERT INTO lessons (unit_id, subject_id, title, sort_order) VALUES (?, ?, ?, ?)')
    .run(unit.id, unit.subject_id, title.trim(), maxOrder + 10);
  const lessonId = info.lastInsertRowid;

  const insertItem = db.prepare(`
    INSERT INTO check_items (lesson_id, unit_id, subject_id, tag, content, sort_order)
    VALUES (?, ?, ?, ?, ?, ?)
  `);

  let itemLines = [];
  if (template_id) {
    const tpl = db.prepare('SELECT * FROM subject_templates WHERE id = ?').get(template_id);
    if (tpl) {
      itemLines = JSON.parse(tpl.items_json || '[]');
    }
  }
  if (Array.isArray(custom_items) && custom_items.length > 0) {
    itemLines = itemLines.concat(custom_items);
  }

  let iOrder = 0;
  for (const rawLine of itemLines) {
    if (!rawLine || !rawLine.trim()) continue;
    iOrder += 10;
    const { tag, content } = parseItemLine(rawLine);
    insertItem.run(lessonId, unit.id, unit.subject_id, tag, content, iOrder);
  }

  res.json({ ok: true, id: lessonId });
});

app.put('/api/lessons/:id', (req, res) => {
  const lessonId = Number(req.params.id);
  const { title } = req.body;
  if (!title || !title.trim()) return res.status(400).json({ error: '课文/小节名称不能为空' });
  db.prepare('UPDATE lessons SET title = ? WHERE id = ?').run(title.trim(), lessonId);
  res.json({ ok: true });
});

app.delete('/api/lessons/:id', (req, res) => {
  const lessonId = Number(req.params.id);
  db.prepare('DELETE FROM lessons WHERE id = ?').run(lessonId);
  res.json({ ok: true });
});

// --- 具体复习检查点 CRUD ---
app.post('/api/items', (req, res) => {
  const { lesson_id, tag, content, detail, note } = req.body;
  const lesson = db.prepare('SELECT * FROM lessons WHERE id = ?').get(lesson_id);
  if (!lesson) return res.status(404).json({ error: '所属课文/小节不存在' });
  if (!content || !content.trim()) return res.status(400).json({ error: '检查项内容不能为空' });

  const maxOrder = db.prepare('SELECT COALESCE(MAX(sort_order), 0) as m FROM check_items WHERE lesson_id = ?').get(lesson_id).m;
  const info = db.prepare(`
    INSERT INTO check_items (lesson_id, unit_id, subject_id, tag, content, detail, note, sort_order)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?)
  `).run(
    lesson.id,
    lesson.unit_id,
    lesson.subject_id,
    (tag || '概念').trim(),
    content.trim(),
    (detail || '').trim(),
    (note || '').trim(),
    maxOrder + 10
  );
  res.json({ ok: true, id: info.lastInsertRowid });
});

app.put('/api/items/:id', (req, res) => {
  const itemId = Number(req.params.id);
  const { tag, content, detail, note } = req.body;
  db.prepare(`
    UPDATE check_items SET 
      tag = COALESCE(?, tag),
      content = COALESCE(?, content),
      detail = COALESCE(?, detail),
      note = COALESCE(?, note),
      updated_at = datetime('now', 'localtime')
    WHERE id = ?
  `).run(
    tag !== undefined ? tag.trim() : null,
    content !== undefined ? content.trim() : null,
    detail !== undefined ? detail.trim() : null,
    note !== undefined ? note.trim() : null,
    itemId
  );
  res.json({ ok: true });
});

app.delete('/api/items/:id', (req, res) => {
  const itemId = Number(req.params.id);
  db.prepare('DELETE FROM check_items WHERE id = ?').run(itemId);
  res.json({ ok: true });
});

// --- 模板维护接口 ---
app.post('/api/templates', (req, res) => {
  const { subject_id, name, items } = req.body;
  if (!subject_id || !name || !Array.isArray(items)) return res.status(400).json({ error: '参数不完整' });
  const info = db.prepare(`
    INSERT INTO subject_templates (subject_id, name, items_json, sort_order)
    VALUES (?, ?, ?, 50)
  `).run(subject_id, name.trim(), JSON.stringify(items));
  res.json({ ok: true, id: info.lastInsertRowid });
});

// --- 开启新一轮复习（归档当前进度并重置勾选） ---
app.post('/api/rounds/reset', (req, res) => {
  const { subject_id, round_name, keep_starred } = req.body;
  const keepStar = keep_starred !== false;

  if (subject_id) {
    const sub = db.prepare('SELECT * FROM subjects WHERE id = ?').get(subject_id);
    if (!sub) return res.status(404).json({ error: '学科不存在' });
    const stats = db.prepare(`
      SELECT COUNT(*) as total,
             SUM(CASE WHEN checked = 1 THEN 1 ELSE 0 END) as checked,
             SUM(CASE WHEN starred = 1 THEN 1 ELSE 0 END) as starred
      FROM check_items WHERE subject_id = ?
    `).get(subject_id);

    db.prepare(`
      INSERT INTO review_rounds (round_name, subject_name, total_items, checked_items, starred_items)
      VALUES (?, ?, ?, ?, ?)
    `).run(round_name || '阶段复习归档', sub.name, stats.total || 0, stats.checked || 0, stats.starred || 0);

    if (keepStar) {
      db.prepare('UPDATE check_items SET checked = 0 WHERE subject_id = ?').run(subject_id);
    } else {
      db.prepare('UPDATE check_items SET checked = 0, starred = 0 WHERE subject_id = ?').run(subject_id);
    }
  } else {
    const stats = db.prepare(`
      SELECT COUNT(*) as total,
             SUM(CASE WHEN checked = 1 THEN 1 ELSE 0 END) as checked,
             SUM(CASE WHEN starred = 1 THEN 1 ELSE 0 END) as starred
      FROM check_items
    `).get();
    db.prepare(`
      INSERT INTO review_rounds (round_name, subject_name, total_items, checked_items, starred_items)
      VALUES (?, '全部学科', ?, ?, ?)
    `).run(round_name || '全科阶段复习归档', stats.total || 0, stats.checked || 0, stats.starred || 0);

    if (keepStar) {
      db.prepare('UPDATE check_items SET checked = 0').run();
    } else {
      db.prepare('UPDATE check_items SET checked = 0, starred = 0').run();
    }
  }

  res.json({ ok: true });
});

app.listen(PORT, HOST, () => {
  console.log(`[StudyCheck] 服务已启动: http://${HOST}:${PORT}`);
});
