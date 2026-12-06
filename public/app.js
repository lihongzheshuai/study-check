(() => {
  'use strict';

  const STORAGE_KEYS = {
    activeSubject: 'study_active_subject_id',
    collapsedLessons: 'study_collapsed_lessons'
  };

  const state = {
    subjects: [],
    activeSubjectId: null,
    activeUnitId: null,
    tree: [],
    filter: 'all', // 'all' | 'todo' | 'done'
    search: '',
    editMode: false,
    collapsedLessons: loadJsonStorage(STORAGE_KEYS.collapsedLessons, {}),
    openDetails: {}
  };

  let pendingTextSubmit = null;
  let pendingConfirmAction = null;
  let toastTimer = null;
  let prePrintDetailsState = null;

  // ==========================================
  // 工具与 API
  // ==========================================
  function loadJsonStorage(key, fallback) {
    try {
      const raw = localStorage.getItem(key);
      return raw ? JSON.parse(raw) : fallback;
    } catch {
      return fallback;
    }
  }

  function escapeHtml(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function showToast(msg) {
    const el = document.getElementById('toast');
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      el.hidden = true;
    }, 2200);
  }

  async function api(url, options = {}) {
    const method = (options.method || 'GET').toUpperCase();
    const res = await fetch(url, {
      cache: 'no-store',
      ...options,
      method,
      headers: {
        'Content-Type': 'application/json',
        ...(options.headers || {})
      }
    });
    if (!res.ok) {
      const err = await res.json().catch(() => ({ error: '请求失败' }));
      throw new Error(err.error || '请求失败');
    }
    return res.json();
  }

  function getTagClass(tag) {
    const t = String(tag || '');
    if (t.includes('字') || t.includes('词') || t.includes('短语') || t.includes('听写')) return 'tag-words';
    if (t.includes('常识') || t.includes('概念') || t.includes('观点') || t.includes('定义') || t.includes('人物')) return 'tag-lit';
    if (t.includes('背') || t.includes('默') || t.includes('法则') || t.includes('公式') || t.includes('语法') || t.includes('规律') || t.includes('必背')) return 'tag-recite';
    if (t.includes('易错') || t.includes('排雷') || t.includes('实验')) return 'tag-warn';
    return 'tag-default';
  }

  function findItem(itemId) {
    for (const unit of state.tree) {
      for (const lesson of unit.lessons) {
        for (const item of lesson.items) {
          if (item.id === itemId) return { unit, lesson, item };
        }
      }
    }
    return null;
  }

  function findUnit(unitId) {
    return state.tree.find(u => u.id === unitId) || null;
  }

  function findLesson(lessonId) {
    for (const unit of state.tree) {
      for (const lesson of unit.lessons) {
        if (lesson.id === lessonId) return { unit, lesson };
      }
    }
    return null;
  }

  function getActiveSubject() {
    return state.subjects.find(s => s.id === state.activeSubjectId) || null;
  }

  // ==========================================
  // 数据加载
  // ==========================================
  async function loadBootstrap(subjectId = null) {
    const targetId = subjectId || state.activeSubjectId || localStorage.getItem(STORAGE_KEYS.activeSubject) || '';
    const query = targetId ? `?subject_id=${encodeURIComponent(targetId)}` : '';
    const data = await api(`/api/bootstrap${query}`);
    state.subjects = data.subjects || [];
    state.activeSubjectId = data.activeSubjectId;
    state.tree = data.tree || [];
    if (!state.tree.some(u => u.id === state.activeUnitId)) {
      state.activeUnitId = state.tree.length ? state.tree[0].id : null;
    }
    if (state.activeSubjectId) {
      localStorage.setItem(STORAGE_KEYS.activeSubject, String(state.activeSubjectId));
    }
    renderAll();
  }

  // ==========================================
  // 渲染
  // ==========================================
  function renderAll() {
    document.body.classList.toggle('is-edit-mode', state.editMode);
    const btnEdit = document.getElementById('btnToggleEdit');
    btnEdit.classList.toggle('is-active', state.editMode);
    btnEdit.setAttribute('aria-pressed', String(state.editMode));
    document.getElementById('editBtnLabel').textContent = state.editMode ? '完成编辑' : '编辑清单';

    renderOverallBadge();
    renderSubjectTabs();
    renderCountsAndProgress();
    renderUnitNav();
    renderChecklist();
    updatePrintHeader();
  }

  function renderOverallBadge() {
    const visible = state.subjects.filter(s => s.visible === 1);
    const total = visible.reduce((sum, s) => sum + (s.total_items || 0), 0);
    const checked = visible.reduce((sum, s) => sum + (s.checked_items || 0), 0);
    const pct = total > 0 ? Math.round((checked / total) * 100) : 0;
    document.getElementById('overallText').textContent = `全科总进度 ${checked}/${total} · ${pct}%`;
  }

  function renderSubjectTabs() {
    const container = document.getElementById('subjectTabs');
    const visible = state.subjects.filter(s => s.visible === 1);
    if (!visible.length) {
      container.innerHTML = '<span class="subject-tab-stat" style="padding:10px 0">暂无可见学科，请点击右上角「学科管理」添加</span>';
      return;
    }

    container.innerHTML = visible.map(sub => {
      const active = sub.id === state.activeSubjectId;
      return `
        <button
          type="button"
          role="tab"
          aria-selected="${active}"
          class="subject-tab${active ? ' is-active' : ''}"
          data-action="select-subject"
          data-id="${sub.id}"
        >
          <span>${escapeHtml(sub.name)}</span>
          <span class="subject-tab-stat">(${sub.checked_items}/${sub.total_items})</span>
        </button>
      `;
    }).join('');
  }

  function renderCountsAndProgress() {
    let total = 0;
    let done = 0;
    for (const unit of state.tree) {
      for (const lesson of unit.lessons) {
        for (const item of lesson.items) {
          total++;
          if (item.checked === 1) done++;
        }
      }
    }
    const todo = total - done;
    const pct = total > 0 ? Math.round((done / total) * 100) : 0;

    document.getElementById('countAll').textContent = String(total);
    document.getElementById('countTodo').textContent = String(todo);
    document.getElementById('countDone').textContent = String(done);

    for (const btn of document.querySelectorAll('.seg-btn')) {
      btn.classList.toggle('is-active', btn.dataset.filter === state.filter);
    }

    const activeSub = getActiveSubject();
    const subLabel = activeSub
      ? `${activeSub.name}${activeSub.version ? ` · ${activeSub.version}` : ''} · 已掌握 ${done} / ${total}`
      : '暂无学科';

    document.getElementById('subjectProgressText').textContent = subLabel;
    document.getElementById('subjectProgressPct').textContent = `${pct}%`;
    document.getElementById('subjectProgressFill').style.width = `${pct}%`;
    document.getElementById('subjectProgressBar').setAttribute('aria-valuenow', String(pct));
  }

  function renderUnitNav() {
    const nav = document.getElementById('unitNav');
    if (!state.tree.length) {
      nav.innerHTML = '<div class="empty-lesson">暂无章节</div>';
      return;
    }

    nav.innerHTML = state.tree.map(unit => {
      const done = unit.total_items > 0 && unit.checked_items === unit.total_items;
      const active = unit.id === state.activeUnitId;
      const shortTitle = unit.title.replace(/（.*?）/g, '').trim() || unit.title;
      return `
        <a
          href="#unit-${unit.id}"
          class="unit-nav-link${active ? ' is-active' : ''}${done ? ' is-done' : ''}"
          data-unit-nav="${unit.id}"
        >
          <span class="unit-nav-name">${escapeHtml(shortTitle)}</span>
          <span class="unit-nav-count">${unit.checked_items}/${unit.total_items}</span>
        </a>
      `;
    }).join('');
  }

  function parseWordPinyinLine(line) {
    const parts = line.split(' · ').map(s => s.trim()).filter(Boolean);
    if (!parts.length) return null;
    const pairs = [];
    for (const part of parts) {
      const open = part.indexOf('(');
      const close = part.lastIndexOf(')');
      if (open <= 0 || close !== part.length - 1 || close <= open + 1) return null;
      const word = part.slice(0, open).trim();
      const py = part.slice(open + 1, close).trim();
      if (!word || !py || word.includes('(') || py.includes('(')) return null;
      if (word.length > 10 || /[，；：]/.test(py)) return null;
      pairs.push([word, py]);
    }
    return pairs;
  }

  function renderDetailHtml(detail) {
    const lines = String(detail || '').split(/\r?\n/);
    const out = [];
    for (const raw of lines) {
      const line = raw.trim();
      if (!line) continue;
      if (line.startsWith('【') && line.endsWith('】')) {
        const isWarn = /易错|错题|补漏|错别字|避坑|纠错|易混/.test(line);
        out.push(`<div class="detail-sec-title${isWarn ? ' is-warn' : ''}">${escapeHtml(line)}</div>`);
        continue;
      }
      const pairs = parseWordPinyinLine(line);
      if (pairs) {
        const chips = pairs.map(([w, py]) =>
          `<span class="word-chip"><span class="word-han">${escapeHtml(w)}</span><span class="word-py">${escapeHtml(py)}</span></span>`
        ).join('');
        out.push(`<div class="word-grid">${chips}</div>`);
        continue;
      }
      if (line.startsWith('· ')) {
        const rest = line.slice(2);
        const colonIdx = rest.indexOf('：');
        if (colonIdx > 0 && colonIdx <= 14) {
          const key = rest.slice(0, colonIdx);
          const val = rest.slice(colonIdx + 1);
          out.push(`<div class="detail-bullet"><span class="detail-key">${escapeHtml(key)}：</span>${escapeHtml(val)}</div>`);
        } else {
          out.push(`<div class="detail-bullet">${escapeHtml(rest)}</div>`);
        }
        continue;
      }
      out.push(`<div class="detail-line">${escapeHtml(line)}</div>`);
    }
    return out.join('');
  }

  function syncToggleAllDetailsButton() {
    const btn = document.getElementById('btnToggleAllDetails');
    if (!btn) return;
    const boxes = document.querySelectorAll('#checklistContainer details.item-detail-box');
    if (!boxes.length) {
      btn.hidden = true;
      btn.setAttribute('aria-expanded', 'false');
      return;
    }
    btn.hidden = false;
    const allOpen = Array.prototype.every.call(boxes, d => d.open);
    btn.setAttribute('aria-expanded', String(allOpen));
  }

  function toggleAllDetails(expand) {
    const boxes = document.querySelectorAll('#checklistContainer details.item-detail-box');
    for (const details of boxes) {
      details.open = expand;
      if (details.dataset.itemDetail) {
        state.openDetails[details.dataset.itemDetail] = expand;
      }
    }
    syncToggleAllDetailsButton();
  }

  function itemMatches(item, lessonTitle, unitTitle) {
    if (state.filter === 'todo' && item.checked === 1) return false;
    if (state.filter === 'done' && item.checked !== 1) return false;
    if (state.search) {
      const q = state.search.toLowerCase();
      const hay = `${unitTitle} ${lessonTitle} ${item.tag} ${item.content} ${item.detail || ''} ${item.note || ''}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  }

  function renderChecklist() {
    const container = document.getElementById('checklistContainer');

    if (!state.activeSubjectId) {
      container.innerHTML = `
        <div class="empty-state">
          <p class="empty-state-title">还没有学科清单</p>
          <p class="empty-state-desc">点击右上角「学科管理」创建一个学科开始记录。</p>
        </div>
      `;
      syncToggleAllDetailsButton();
      return;
    }

    if (!state.tree.length) {
      container.innerHTML = `
        <div class="empty-state">
          <p class="empty-state-title">当前学科还没有知识点</p>
          <p class="empty-state-desc">可以新增单元逐课录入，或用顶部「大纲编辑」一次性粘贴 Markdown 清单。</p>
          <button type="button" class="btn btn-primary" data-action="add-unit">+ 新增第一个单元</button>
        </div>
      `;
      syncToggleAllDetailsButton();
      return;
    }

    const searchLower = state.search ? state.search.toLowerCase() : '';
    const unitBlocks = [];
    for (const unit of state.tree) {
      const lessonBlocks = [];
      for (const lesson of unit.lessons) {
        const matchedItems = lesson.items.filter(it => itemMatches(it, lesson.title, unit.title));
        const hasFilter = state.filter !== 'all' || Boolean(state.search);
        if (!state.editMode && hasFilter && matchedItems.length === 0) {
          continue;
        }

        const isAllDone = lesson.total_items > 0 && lesson.checked_items === lesson.total_items;
        const isCollapsed = Boolean(state.collapsedLessons[lesson.id]);

        const itemsHtml = matchedItems.map(item => {
          const checked = item.checked === 1;
          const tagCls = getTagClass(item.tag);
          const hasDetail = Boolean(item.detail && item.detail.trim());
          const searchMatchedDetail = Boolean(
            hasDetail && searchLower && item.detail.toLowerCase().includes(searchLower)
          );
          const isDetailOpen = Boolean(state.openDetails[item.id] || searchMatchedDetail);

          return `
            <li class="item-row${checked ? ' is-checked' : ''}" data-item-id="${item.id}">
              <div class="item-head">
                <label class="item-check-label">
                  <input
                    type="checkbox"
                    class="item-checkbox"
                    data-action="toggle-item"
                    data-id="${item.id}"
                    ${checked ? 'checked' : ''}
                  />
                  <span class="item-main">
                    <span class="item-line">
                      <span class="tag-pill ${tagCls}">${escapeHtml(item.tag || '要点')}</span>
                      <span class="item-text">${escapeHtml(item.content)}</span>
                    </span>
                    ${item.note ? `<span class="item-note">备注：${escapeHtml(item.note)}</span>` : ''}
                  </span>
                </label>
                <div class="item-actions">
                  <button type="button" class="icon-btn" data-action="edit-item" data-id="${item.id}">编辑</button>
                  <button type="button" class="icon-btn icon-btn-danger" data-action="delete-item" data-id="${item.id}">删除</button>
                </div>
              </div>
              ${hasDetail ? `
                <details class="item-detail-box" data-item-detail="${item.id}"${isDetailOpen ? ' open' : ''}>
                  <summary class="item-detail-summary">家长对照考点</summary>
                  <div class="item-detail-content">${renderDetailHtml(item.detail)}</div>
                </details>
              ` : ''}
            </li>
          `;
        }).join('');

        lessonBlocks.push(`
          <article class="lesson-card${isAllDone ? ' is-all-done' : ''}">
            <div class="lesson-actions">
              <button
                type="button"
                class="icon-btn${isAllDone ? '' : ' icon-btn-accent'}"
                data-action="check-all-lesson"
                data-id="${lesson.id}"
                data-checked="${isAllDone ? '0' : '1'}"
              >
                ${isAllDone ? '取消全选' : '本课全选'}
              </button>
              <button type="button" class="icon-btn edit-only" data-action="rename-lesson" data-id="${lesson.id}">改名</button>
              <button type="button" class="icon-btn icon-btn-danger edit-only" data-action="delete-lesson" data-id="${lesson.id}">删除</button>
            </div>
            <details class="lesson-details" data-lesson-id="${lesson.id}"${isCollapsed ? '' : ' open'}>
              <summary class="lesson-summary">
                <span class="lesson-title">${escapeHtml(lesson.title)}</span>
                <span class="lesson-count">${isAllDone ? `${lesson.checked_items}/${lesson.total_items} 已掌握` : `${lesson.checked_items}/${lesson.total_items}`}</span>
              </summary>
              <div class="lesson-body">
                ${itemsHtml ? `<ul class="item-list">${itemsHtml}</ul>` : '<div class="empty-lesson">本课暂无知识点</div>'}
                <form class="quick-add-form edit-only" data-quick-add-lesson="${lesson.id}">
                  <input
                    type="text"
                    name="tag"
                    list="tagSuggestions"
                    class="quick-add-tag"
                    value="字词"
                    placeholder="分类"
                    aria-label="知识点分类"
                  />
                  <input
                    type="text"
                    name="content"
                    class="quick-add-content"
                    placeholder="添加本课知识点，回车保存…"
                    aria-label="知识点内容"
                  />
                  <button type="submit" class="btn btn-primary btn-sm">添加</button>
                </form>
              </div>
            </details>
          </article>
        `);
      }

      if (!state.editMode && lessonBlocks.length === 0) continue;

      unitBlocks.push(`
        <section id="unit-${unit.id}" class="unit-section" data-unit-section="${unit.id}">
          <div class="unit-header">
            <div class="unit-title-group">
              <h2 class="unit-title">${escapeHtml(unit.title)}</h2>
              <span class="unit-stat">${unit.checked_items} / ${unit.total_items}</span>
            </div>
            <div class="unit-actions">
              <button type="button" class="link-btn" data-action="add-lesson" data-id="${unit.id}">+ 新增课文</button>
              <button type="button" class="icon-btn edit-only" data-action="rename-unit" data-id="${unit.id}">改名</button>
              <button type="button" class="icon-btn icon-btn-danger edit-only" data-action="delete-unit" data-id="${unit.id}">删除</button>
            </div>
          </div>
          <div class="lesson-list">
            ${lessonBlocks.length ? lessonBlocks.join('') : '<div class="empty-lesson">本单元暂无课文，点击右侧「+ 新增课文」添加</div>'}
          </div>
        </section>
      `);
    }

    if (!unitBlocks.length) {
      const msg = state.filter === 'todo'
        ? '当前学科知识点已全部掌握'
        : '没有找到匹配的知识点';
      container.innerHTML = `
        <div class="empty-state">
          <p class="empty-state-title">${msg}</p>
          <p class="empty-state-desc">切换上方筛选状态或清空搜索关键词查看其他内容。</p>
        </div>
      `;
      syncToggleAllDetailsButton();
      return;
    }

    container.innerHTML = unitBlocks.join('');
    syncToggleAllDetailsButton();
  }

  // ==========================================
  // 导出与打印
  // ==========================================
  function updatePrintHeader() {
    const sub = getActiveSubject();
    const title = sub
      ? `${sub.name}${sub.version ? `（${sub.version}）` : ''} — 复习清单`
      : '知识点复习清单';
    const filterName = state.filter === 'todo' ? '仅未完成项' : state.filter === 'done' ? '已完成项' : '全部知识点';
    const total = sub ? sub.total_items : 0;
    const checked = sub ? sub.checked_items : 0;
    const pct = total > 0 ? Math.round((checked / total) * 100) : 0;
    const now = new Date();
    const dateStr = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;

    document.getElementById('printSubjectTitle').textContent = title;
    document.getElementById('printDate').textContent = `打印日期：${dateStr}`;
    document.getElementById('printProgressMeta').textContent =
      `打印范围：${filterName}${state.search ? `（关键词：${state.search}）` : ''} · 当前进度：${checked} / ${total}（${pct}%）`;
  }

  function triggerPrint() {
    updatePrintHeader();
    window.print();
  }

  function buildExportUrl(format, scope, filter, includeDetail = '1') {
    const params = new URLSearchParams({
      format,
      scope,
      filter,
      include_detail: String(includeDetail)
    });
    if (scope === 'current' && state.activeSubjectId) {
      params.set('subject_id', String(state.activeSubjectId));
    }
    return `/api/export?${params.toString()}`;
  }

  function triggerExportDownload(format, scope = 'current', filter = 'all', includeDetail = '1') {
    const url = buildExportUrl(format, scope, filter, includeDetail);
    const a = document.createElement('a');
    a.href = url;
    a.download = '';
    document.body.appendChild(a);
    a.click();
    a.remove();
    const labels = { md: 'Markdown (.md)', html: '打印版网页 (.html)', csv: 'Excel 表格 (.csv)' };
    showToast(`正在导出 ${labels[format] || format}…`);
  }

  function openExportModal() {
    const sub = getActiveSubject();
    document.getElementById('exportCurrentLabel').textContent = sub ? `当前学科（${sub.name}）` : '当前学科';
    document.getElementById('exportDialog').showModal();
  }

  // ==========================================
  // 勾选交互（乐观更新）
  // ==========================================
  async function toggleItem(itemId, checkedBool) {
    const found = findItem(itemId);
    if (!found) return;
    const { unit, lesson, item } = found;
    const nextVal = checkedBool ? 1 : 0;
    if (item.checked === nextVal) return;

    const delta = nextVal - item.checked;
    item.checked = nextVal;
    lesson.checked_items += delta;
    unit.checked_items += delta;
    const sub = getActiveSubject();
    if (sub) sub.checked_items += delta;

    renderAll();

    try {
      await api(`/api/items/${itemId}/toggle`, {
        method: 'PATCH',
        body: JSON.stringify({ checked: checkedBool })
      });
    } catch {
      showToast('保存失败，正在刷新');
      loadBootstrap();
    }
  }

  async function toggleWholeLesson(lessonId, checked) {
    try {
      await api(`/api/lessons/${lessonId}/check-all`, {
        method: 'POST',
        body: JSON.stringify({ checked })
      });
      showToast(checked ? '本课已全部标记掌握' : '已取消本课勾选');
      await loadBootstrap();
    } catch (e) {
      showToast(e.message || '操作失败');
    }
  }

  // ==========================================
  // 弹窗交互
  // ==========================================
  function openTextModal({ title, label, placeholder, value = '', onSubmit }) {
    document.getElementById('textDialogTitle').textContent = title;
    document.getElementById('textDialogLabel').textContent = label;
    const input = document.getElementById('textFormInput');
    input.placeholder = placeholder || '';
    input.value = value;
    pendingTextSubmit = onSubmit;
    document.getElementById('textDialog').showModal();
    input.select();
  }

  function openConfirmModal({ title, message, confirmLabel = '确认删除', onConfirm }) {
    document.getElementById('confirmDialogTitle').textContent = title;
    document.getElementById('confirmDialogMessage').textContent = message;
    document.getElementById('confirmDialogSubmit').textContent = confirmLabel;
    pendingConfirmAction = onConfirm;
    document.getElementById('confirmDialog').showModal();
  }

  function openItemModal(itemId) {
    const found = findItem(itemId);
    if (!found) return;
    document.getElementById('itemDialogTitle').textContent = '编辑知识点';
    document.getElementById('itemFormId').value = String(found.item.id);
    document.getElementById('itemFormLessonId').value = String(found.lesson.id);
    document.getElementById('itemFormTag').value = found.item.tag || '要点';
    document.getElementById('itemFormContent').value = found.item.content || '';
    document.getElementById('itemFormDetail').value = found.item.detail || '';
    document.getElementById('itemFormNote').value = found.item.note || '';
    document.getElementById('btnDeleteItemInModal').hidden = false;
    document.getElementById('itemDialog').showModal();
  }

  function openLessonModal(unitId) {
    document.getElementById('lessonFormUnitId').value = String(unitId);
    document.getElementById('lessonFormTitle').value = '';
    document.getElementById('lessonFormExtra').value = '';
    document.getElementById('lessonDialog').showModal();
  }

  async function openOutlineModal() {
    const sub = getActiveSubject();
    if (!sub) return;
    document.getElementById('outlineDialogTitle').textContent = `${sub.name} · 大纲批量编辑`;
    try {
      const data = await api(`/api/subjects/${sub.id}/outline`);
      document.getElementById('outlineTextarea').value = data.outline || '';
      document.getElementById('outlineDialog').showModal();
    } catch (e) {
      showToast(e.message || '加载大纲失败');
    }
  }

  function renderSubjectManagerList() {
    const box = document.getElementById('subjectManagerList');
    if (!state.subjects.length) {
      box.innerHTML = '<div class="empty-lesson">暂无学科</div>';
      return;
    }

    box.innerHTML = state.subjects.map(sub => `
      <div class="subject-manager-row${sub.visible === 1 ? '' : ' is-hidden-sub'}">
        <div class="subject-manager-info">
          <div class="subject-manager-name">${escapeHtml(sub.name)}</div>
          <div class="subject-manager-meta">
            ${sub.version ? `${escapeHtml(sub.version)} · ` : ''}已掌握 ${sub.checked_items}/${sub.total_items}
          </div>
        </div>
        <div class="subject-manager-actions">
          <button type="button" class="icon-btn" data-action="toggle-subject-vis" data-id="${sub.id}">
            ${sub.visible === 1 ? '隐藏' : '显示'}
          </button>
          <button type="button" class="icon-btn" data-action="rename-subject" data-id="${sub.id}">改名</button>
          <button type="button" class="icon-btn" data-action="reset-subject" data-id="${sub.id}">重置进度</button>
          <button type="button" class="icon-btn icon-btn-danger" data-action="delete-subject" data-id="${sub.id}">删除</button>
        </div>
      </div>
    `).join('');
  }

  function openSubjectModal() {
    renderSubjectManagerList();
    document.getElementById('subjectDialog').showModal();
  }

  // ==========================================
  // 事件绑定
  // ==========================================
  function bindEvents() {
    document.getElementById('btnToggleEdit').addEventListener('click', () => {
      state.editMode = !state.editMode;
      renderAll();
    });

    document.getElementById('btnOpenOutline').addEventListener('click', openOutlineModal);
    document.getElementById('btnOpenExport').addEventListener('click', openExportModal);
    document.getElementById('btnPrint').addEventListener('click', triggerPrint);
    document.getElementById('btnQuickPrint').addEventListener('click', triggerPrint);
    document.getElementById('btnOpenSubjects').addEventListener('click', openSubjectModal);

    document.getElementById('btnQuickExportMd').addEventListener('click', () => {
      if (!state.activeSubjectId) return;
      triggerExportDownload('md', 'current', state.filter === 'todo' ? 'todo' : 'all');
    });

    // 导出弹窗格式按钮
    document.getElementById('exportDialog').addEventListener('click', (e) => {
      const card = e.target.closest('[data-export-format]');
      if (!card) return;
      const scope = document.querySelector('input[name="exportScope"]:checked')?.value || 'current';
      const filter = document.querySelector('input[name="exportFilter"]:checked')?.value || 'all';
      const includeDetail = document.querySelector('input[name="exportDetail"]:checked')?.value || '1';
      triggerExportDownload(card.dataset.exportFormat, scope, filter, includeDetail);
    });

    document.getElementById('btnCopyExportMd').addEventListener('click', async () => {
      const scope = document.querySelector('input[name="exportScope"]:checked')?.value || 'current';
      const filter = document.querySelector('input[name="exportFilter"]:checked')?.value || 'all';
      const includeDetail = document.querySelector('input[name="exportDetail"]:checked')?.value || '1';
      try {
        const res = await fetch(buildExportUrl('md', scope, filter, includeDetail), { cache: 'no-store' });
        if (!res.ok) throw new Error('生成内容失败');
        const text = await res.text();
        await navigator.clipboard.writeText(text);
        showToast('已复制 Markdown 清单到剪贴板');
      } catch (err) {
        showToast(err.message || '复制失败');
      }
    });

    document.getElementById('btnPrintFromExport').addEventListener('click', () => {
      document.getElementById('exportDialog').close();
      setTimeout(triggerPrint, 60);
    });

    const openAddUnit = () => {
      if (!state.activeSubjectId) return;
      openTextModal({
        title: '新增单元',
        label: '单元名称',
        placeholder: '例如：第一单元：四季美景',
        onSubmit: async (title) => {
          await api('/api/units', {
            method: 'POST',
            body: JSON.stringify({ subject_id: state.activeSubjectId, title })
          });
          showToast('已新增单元');
          await loadBootstrap();
        }
      });
    };

    document.getElementById('btnAddUnitAside').addEventListener('click', openAddUnit);

    // 筛选切换
    document.querySelector('.segmented').addEventListener('click', (e) => {
      const btn = e.target.closest('.seg-btn');
      if (!btn) return;
      state.filter = btn.dataset.filter;
      renderAll();
    });

    // 搜索
    document.getElementById('searchInput').addEventListener('input', (e) => {
      state.search = e.target.value.trim();
      renderChecklist();
      updatePrintHeader();
    });

    // 章节目录点击高亮
    document.getElementById('unitNav').addEventListener('click', (e) => {
      const link = e.target.closest('[data-unit-nav]');
      if (!link) return;
      state.activeUnitId = Number(link.dataset.unitNav);
      renderUnitNav();
    });

    // 滚动同步左侧章节高亮
    const canvas = document.getElementById('mainCanvas');
    canvas.addEventListener('scroll', () => {
      const sections = canvas.querySelectorAll('[data-unit-section]');
      if (!sections.length) return;
      const topOffset = canvas.getBoundingClientRect().top + 48;
      let currentId = Number(sections[0].dataset.unitSection);
      for (const sec of sections) {
        if (sec.getBoundingClientRect().top <= topOffset) {
          currentId = Number(sec.dataset.unitSection);
        } else {
          break;
        }
      }
      if (currentId !== state.activeUnitId) {
        state.activeUnitId = currentId;
        renderUnitNav();
      }
    }, { passive: true });

    // 打印前后自动展开与还原折叠课文
    window.addEventListener('beforeprint', () => {
      updatePrintHeader();
      prePrintDetailsState = [];
      for (const d of document.querySelectorAll('details.lesson-details')) {
        prePrintDetailsState.push([d, d.open]);
        d.open = true;
      }
    });

    window.addEventListener('afterprint', () => {
      if (!prePrintDetailsState) return;
      for (const [d, wasOpen] of prePrintDetailsState) {
        d.open = wasOpen;
      }
      prePrintDetailsState = null;
    });

    // 全局点击委托
    document.addEventListener('click', (e) => {
      const closeBtn = e.target.closest('[data-close-dialog]');
      if (closeBtn) {
        const dlg = document.getElementById(closeBtn.dataset.closeDialog);
        if (dlg && dlg.open) dlg.close();
        return;
      }

      const chip = e.target.closest('[data-pick-tag]');
      if (chip) {
        document.getElementById('itemFormTag').value = chip.dataset.pickTag;
        return;
      }

      const actionEl = e.target.closest('[data-action]');
      if (!actionEl) return;

      const action = actionEl.dataset.action;
      const id = Number(actionEl.dataset.id);

      switch (action) {
        case 'select-subject':
          if (id && id !== state.activeSubjectId) {
            state.activeUnitId = null;
            loadBootstrap(id).then(() => {
              document.getElementById('mainCanvas').scrollTop = 0;
            });
          }
          break;

        case 'add-unit':
          openAddUnit();
          break;

        case 'rename-unit': {
          const unit = findUnit(id);
          if (!unit) break;
          openTextModal({
            title: '重命名单元',
            label: '单元名称',
            value: unit.title,
            onSubmit: async (title) => {
              await api(`/api/units/${id}`, { method: 'PUT', body: JSON.stringify({ title }) });
              showToast('已更新单元名称');
              await loadBootstrap();
            }
          });
          break;
        }

        case 'delete-unit': {
          const unit = findUnit(id);
          if (!unit) break;
          openConfirmModal({
            title: '删除单元',
            message: `确定删除「${unit.title}」及其下属全部课文和知识点吗？`,
            onConfirm: async () => {
              await api(`/api/units/${id}`, { method: 'DELETE' });
              showToast('已删除单元');
              await loadBootstrap();
            }
          });
          break;
        }

        case 'add-lesson':
          openLessonModal(id);
          break;

        case 'rename-lesson': {
          const found = findLesson(id);
          if (!found) break;
          openTextModal({
            title: '重命名课文 / 小节',
            label: '课文 / 小节名称',
            value: found.lesson.title,
            onSubmit: async (title) => {
              await api(`/api/lessons/${id}`, { method: 'PUT', body: JSON.stringify({ title }) });
              showToast('已更新名称');
              await loadBootstrap();
            }
          });
          break;
        }

        case 'delete-lesson': {
          const found = findLesson(id);
          if (!found) break;
          openConfirmModal({
            title: '删除课文 / 小节',
            message: `确定删除「${found.lesson.title}」及其下属知识点吗？`,
            onConfirm: async () => {
              await api(`/api/lessons/${id}`, { method: 'DELETE' });
              showToast('已删除课文');
              await loadBootstrap();
            }
          });
          break;
        }

        case 'check-all-lesson':
          toggleWholeLesson(id, actionEl.dataset.checked === '1');
          break;

        case 'edit-item':
          openItemModal(id);
          break;

        case 'delete-item': {
          const found = findItem(id);
          if (!found) break;
          openConfirmModal({
            title: '删除知识点',
            message: `确定删除「${found.item.content}」吗？`,
            onConfirm: async () => {
              await api(`/api/items/${id}`, { method: 'DELETE' });
              showToast('已删除知识点');
              await loadBootstrap();
            }
          });
          break;
        }

        case 'toggle-subject-vis': {
          const sub = state.subjects.find(s => s.id === id);
          if (!sub) break;
          const nextVis = sub.visible !== 1;
          api(`/api/subjects/${id}`, {
            method: 'PUT',
            body: JSON.stringify({ visible: nextVis })
          }).then(async () => {
            if (!nextVis && state.activeSubjectId === id) {
              state.activeSubjectId = null;
              localStorage.removeItem(STORAGE_KEYS.activeSubject);
            }
            await loadBootstrap();
            renderSubjectManagerList();
            showToast(nextVis ? '已显示学科' : '已隐藏学科');
          }).catch(err => showToast(err.message));
          break;
        }

        case 'rename-subject': {
          const sub = state.subjects.find(s => s.id === id);
          if (!sub) break;
          openTextModal({
            title: '重命名学科',
            label: '学科名称',
            value: sub.name,
            onSubmit: async (name) => {
              await api(`/api/subjects/${id}`, { method: 'PUT', body: JSON.stringify({ name }) });
              await loadBootstrap();
              renderSubjectManagerList();
              showToast('已更新学科名称');
            }
          });
          break;
        }

        case 'reset-subject': {
          const sub = state.subjects.find(s => s.id === id);
          if (!sub) break;
          openConfirmModal({
            title: '重置学科进度',
            message: `确定清空「${sub.name}」的所有勾选状态重新复习吗？知识点内容不会被删除。`,
            confirmLabel: '确认重置',
            onConfirm: async () => {
              await api(`/api/subjects/${id}/reset`, { method: 'POST' });
              await loadBootstrap();
              renderSubjectManagerList();
              showToast('已重置勾选进度');
            }
          });
          break;
        }

        case 'delete-subject': {
          const sub = state.subjects.find(s => s.id === id);
          if (!sub) break;
          openConfirmModal({
            title: '删除学科',
            message: `确定永久删除「${sub.name}」及其全部单元、课文和知识点吗？`,
            onConfirm: async () => {
              await api(`/api/subjects/${id}`, { method: 'DELETE' });
              if (state.activeSubjectId === id) {
                state.activeSubjectId = null;
                localStorage.removeItem(STORAGE_KEYS.activeSubject);
              }
              await loadBootstrap();
              renderSubjectManagerList();
              showToast('已删除学科');
            }
          });
          break;
        }
      }
    });

    // 勾选事件委托
    document.getElementById('checklistContainer').addEventListener('change', (e) => {
      const cb = e.target.closest('input[data-action="toggle-item"]');
      if (!cb) return;
      toggleItem(Number(cb.dataset.id), cb.checked);
    });

    // 展开/收起全部考点对照（优先使用原生 Invoker Command，降级监听 click）
    if (Object.hasOwn(HTMLButtonElement.prototype, 'commandForElement')) {
      document.addEventListener('command', (e) => {
        if (e.command !== '--toggle-all-details') return;
        const expand = e.source?.getAttribute('aria-expanded') !== 'true';
        toggleAllDetails(expand);
      }, { capture: true });
    } else {
      document.getElementById('btnToggleAllDetails').addEventListener('click', (e) => {
        const btn = e.currentTarget;
        const expand = btn.getAttribute('aria-expanded') !== 'true';
        toggleAllDetails(expand);
      });
    }

    // 折叠状态记录（课文折叠与考点对照折叠）
    document.getElementById('checklistContainer').addEventListener('toggle', (e) => {
      const details = e.target;
      if (prePrintDetailsState) return;
      if (!(details instanceof HTMLDetailsElement)) return;
      if (details.dataset.lessonId) {
        state.collapsedLessons[details.dataset.lessonId] = !details.open;
        localStorage.setItem(STORAGE_KEYS.collapsedLessons, JSON.stringify(state.collapsedLessons));
      } else if (details.dataset.itemDetail) {
        state.openDetails[details.dataset.itemDetail] = details.open;
        syncToggleAllDetailsButton();
      }
    }, { capture: true });

    // 行内快速添加知识点
    document.getElementById('checklistContainer').addEventListener('submit', async (e) => {
      const form = e.target.closest('form[data-quick-add-lesson]');
      if (!form) return;
      e.preventDefault();
      const lessonId = Number(form.dataset.quickAddLesson);
      const tag = (form.elements.tag.value || '要点').trim();
      const contentInput = form.elements.content;
      const content = (contentInput.value || '').trim();
      if (!content) {
        contentInput.focus();
        return;
      }
      try {
        await api('/api/items', {
          method: 'POST',
          body: JSON.stringify({ lesson_id: lessonId, tag, content })
        });
        contentInput.value = '';
        showToast('已添加知识点');
        await loadBootstrap();
        const nextForm = document.querySelector(`form[data-quick-add-lesson="${lessonId}"] input[name="content"]`);
        if (nextForm) nextForm.focus();
      } catch (err) {
        showToast(err.message || '添加失败');
      }
    });

    // 弹窗表单提交
    document.getElementById('itemForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      const id = Number(document.getElementById('itemFormId').value);
      const tag = document.getElementById('itemFormTag').value.trim() || '要点';
      const content = document.getElementById('itemFormContent').value.trim();
      const detail = document.getElementById('itemFormDetail').value.trim();
      const note = document.getElementById('itemFormNote').value.trim();
      if (!content) return;

      try {
        await api(`/api/items/${id}`, {
          method: 'PUT',
          body: JSON.stringify({ tag, content, detail, note })
        });
        document.getElementById('itemDialog').close();
        showToast('已保存修改');
        await loadBootstrap();
      } catch (err) {
        showToast(err.message || '保存失败');
      }
    });

    document.getElementById('btnDeleteItemInModal').addEventListener('click', () => {
      const id = Number(document.getElementById('itemFormId').value);
      const found = findItem(id);
      if (!found) return;
      document.getElementById('itemDialog').close();
      openConfirmModal({
        title: '删除知识点',
        message: `确定删除「${found.item.content}」吗？`,
        onConfirm: async () => {
          await api(`/api/items/${id}`, { method: 'DELETE' });
          showToast('已删除知识点');
          await loadBootstrap();
        }
      });
    });

    document.getElementById('lessonForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      const unitId = Number(document.getElementById('lessonFormUnitId').value);
      const title = document.getElementById('lessonFormTitle').value.trim();
      if (!title) return;

      const presets = Array.from(document.querySelectorAll('#lessonForm input[name="preset"]:checked'))
        .map(el => el.value);
      const extras = document.getElementById('lessonFormExtra').value
        .split(/\r?\n/)
        .map(s => s.trim())
        .filter(Boolean);

      try {
        await api('/api/lessons', {
          method: 'POST',
          body: JSON.stringify({ unit_id: unitId, title, items: presets.concat(extras) })
        });
        document.getElementById('lessonDialog').close();
        showToast('已新增课文');
        await loadBootstrap();
      } catch (err) {
        showToast(err.message || '添加失败');
      }
    });

    document.getElementById('textForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      const val = document.getElementById('textFormInput').value.trim();
      if (!val || !pendingTextSubmit) return;
      const fn = pendingTextSubmit;
      pendingTextSubmit = null;
      try {
        await fn(val);
        document.getElementById('textDialog').close();
      } catch (err) {
        showToast(err.message || '操作失败');
      }
    });

    document.getElementById('confirmForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      if (!pendingConfirmAction) return;
      const fn = pendingConfirmAction;
      pendingConfirmAction = null;
      document.getElementById('confirmDialog').close();
      try {
        await fn();
      } catch (err) {
        showToast(err.message || '操作失败');
      }
    });

    document.getElementById('outlineForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      const outline = document.getElementById('outlineTextarea').value;
      try {
        await api(`/api/subjects/${state.activeSubjectId}/outline`, {
          method: 'PUT',
          body: JSON.stringify({ outline })
        });
        document.getElementById('outlineDialog').close();
        showToast('大纲已同步保存');
        await loadBootstrap();
      } catch (err) {
        showToast(err.message || '保存大纲失败');
      }
    });

    document.getElementById('btnCopyOutline').addEventListener('click', async () => {
      const ta = document.getElementById('outlineTextarea');
      try {
        await navigator.clipboard.writeText(ta.value);
        showToast('已复制大纲文本');
      } catch {
        ta.select();
        showToast('请按 Ctrl+C 复制');
      }
    });

    document.getElementById('addSubjectForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      const nameEl = document.getElementById('newSubjectName');
      const versionEl = document.getElementById('newSubjectVersion');
      const name = nameEl.value.trim();
      const version = versionEl.value.trim();
      if (!name) return;

      try {
        const res = await api('/api/subjects', {
          method: 'POST',
          body: JSON.stringify({ name, version })
        });
        nameEl.value = '';
        versionEl.value = '';
        await loadBootstrap(res.subjectId);
        renderSubjectManagerList();
        showToast(`已新增学科：${name}`);
      } catch (err) {
        showToast(err.message || '创建失败');
      }
    });

    // 关闭弹窗后清理 returnValue 与挂起回调
    for (const dialog of document.querySelectorAll('dialog')) {
      dialog.addEventListener('close', () => {
        dialog.returnValue = '';
        if (dialog.id === 'textDialog') pendingTextSubmit = null;
        if (dialog.id === 'confirmDialog') pendingConfirmAction = null;
      });
    }

    // Safari 等不支持 closedby="any" 时的点击外部降级
    if (!('closedBy' in HTMLDialogElement.prototype)) {
      const isOutside = (event, dialog) => {
        const rect = dialog.getBoundingClientRect();
        return (
          event.clientX < rect.left ||
          event.clientX > rect.right ||
          event.clientY < rect.top ||
          event.clientY > rect.bottom
        );
      };
      for (const dialog of document.querySelectorAll('dialog[closedby="any"]')) {
        let pressedOutside = false;
        dialog.addEventListener('pointerdown', (e) => {
          pressedOutside = isOutside(e, dialog);
        });
        dialog.addEventListener('pointerup', (e) => {
          if (pressedOutside && isOutside(e, dialog)) {
            dialog.close();
          }
          pressedOutside = false;
        });
      }
    }
  }

  bindEvents();
  loadBootstrap().catch(err => showToast(err.message || '加载数据失败'));
})();
