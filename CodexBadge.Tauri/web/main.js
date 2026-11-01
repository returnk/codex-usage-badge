const view = new URLSearchParams(location.search).get('view') || 'capsule';
document.body.className = `view-${view}`;
const app = document.getElementById('app');
const invoke = (command, args = {}) => window.__TAURI__.core.invoke(command, args);
let themeChoice = 'liquid';
let topmost = false;
let menuRequestId = 0;
let rendering = false;
let renderAgain = false;
let readyReported = false;
let readyQueued = false;
let renderedCreditHint = null;
let renderedDetailSession = 0;
function sendReady() {
  if (readyReported || readyQueued) return;
  readyQueued = true;
  settled(async () => {
    try {
      readyReported = await invoke('window_ready') === true;
      readyQueued = false;
      if (!readyReported) sendReady();
      else reportContent();
    } catch (error) { readyQueued=false; console.error(error); }
  });
}
let layoutQueued = false;
let scaleSync = null;
function syncScale() {
  return scaleSync ||= invoke('sync_webview_scale', {pixelRatio:devicePixelRatio}).finally(() => { scaleSync=null; });
}
function settled(callback) { requestAnimationFrame(() => requestAnimationFrame(callback)); }
function reportLayout() {
  if (view !== 'capsule' || layoutQueued) return;
  layoutQueued = true;
  settled(() => {
    layoutQueued = false;
    window.BadgeGlass?.alignNumber(document.getElementById('percent'));
    const frame = app.querySelector('.capsule-frame').getBoundingClientRect();
    const pill = app.querySelector('.capsule').getBoundingClientRect();
    invoke('report_capsule_layout', { frame:[frame.x,frame.y,frame.width,frame.height],
      capsule:[pill.x,pill.y,pill.width,pill.height], viewport:[innerWidth,innerHeight,devicePixelRatio] }).catch(console.error);
  });
}
function reportContent() {
  syncScale().then(() => settled(() => {
    const buttons = [...document.querySelectorAll('button')].filter(button => !button.hidden).map(button => {
      const r=button.getBoundingClientRect(); return [r.x,r.y,r.width,r.height];
    });
    invoke('set_input_regions', {buttons, draggable:view==='capsule'}).catch(console.error);
    if(view==='detail') {
      const card=app.querySelector('.detail-card');
      if(!card?.children?.length) return;
      const visible=[...card.children].filter(item=>!item.hidden);
      const bottom=Math.max(...visible.map(item=>item.getBoundingClientRect().bottom));
      const height=Math.ceil(bottom-card.getBoundingClientRect().top+(card.scrollTop || 0)+parseFloat(getComputedStyle(card).paddingBottom)+6);
      invoke('report_detail_height', {height, creditHint:renderedCreditHint, detailSession:renderedDetailSession}).catch(console.error);
      if (readyReported) {
        const session = renderedDetailSession;
        invoke('request_celebration',{detailSession:session}).catch(console.error);
      }
    }
  })).catch(console.error);
}
window.addEventListener('resize', () => { reportLayout(); reportContent(); });
function watchPixelRatio() {
  window.matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener('change', () => {
    reportLayout(); reportContent(); watchPixelRatio();
  }, {once:true});
}
watchPixelRatio();
const systemTheme = window.matchMedia('(prefers-color-scheme: dark)');
const applyTheme = () => {
  document.documentElement.dataset.theme = themeChoice === 'system' ? (systemTheme.matches ? 'dark' : 'light')
    : themeChoice === 'frost' ? 'warm' : 'liquid';
};
systemTheme.addEventListener('change', applyTheme);
document.addEventListener('contextmenu', event => event.preventDefault());
document.addEventListener('mousedown', event => {
  if (event.target.closest('button')) event.preventDefault();
});

if (view === 'capsule') {
  app.innerHTML = '<div class="capsule-frame"><div class="capsule"><span class="percentage"><span id="percent">--</span><span id="capsule-unit" hidden>%</span></span><span id="hint-dot" class="hint-dot" aria-hidden="true"></span></div></div>';
  const capsule = app.querySelector('.capsule');
  capsule.addEventListener('contextmenu', event => {
    event.preventDefault();
    invoke('open_capsule_menu');
  });
  capsule.addEventListener('wheel', event => {
    event.preventDefault();
    invoke('cycle_theme', { delta: Math.sign(event.deltaY) * -1 });
  }, { passive: false });
  capsule.addEventListener('dblclick', () => invoke('reset_position', {fromCapsule:true}));
  capsule.addEventListener('pointerdown', event => {
    event.preventDefault();
    if (event.button !== 0 || event.detail > 1) return;
    capsule.setPointerCapture(event.pointerId);
    invoke('start_drag');
  });
  capsule.addEventListener('pointerup', () => invoke('stop_drag'));
  capsule.addEventListener('lostpointercapture', () => invoke('stop_drag'));
} else if (view === 'detail') {
  app.innerHTML = `<div class="card detail-card">
    <div id="primary-section" class="quota-section">
      <div class="top"><span><span id="quota-label">5 小时</span> <small id="five-note"></small> <small id="plan-label" hidden></small></span><strong id="five-percent"><span id="five-value">--</span><small id="five-unit" class="detail-unit">%</small></strong></div>
      <div id="primary-track" class="track" role="progressbar" aria-label="5 小时剩余额度" aria-valuemin="0" aria-valuemax="100"><div id="fill" class="fill"></div></div>
      <div id="five-reset" class="reset muted">暂时无法读取额度</div>
    </div>
    <div id="weekly-section" class="quota-section">
      <div id="weekly-row" class="row weekly"><span>本周剩余</span><strong id="weekly-percent"><span id="week-value">--</span><small class="detail-unit">%</small></strong></div>
      <div id="weekly-track" class="track" role="progressbar" aria-label="本周剩余额度" aria-valuemin="0" aria-valuemax="100"><div id="weekly-fill" class="fill"></div></div>
      <div class="row weekly-reset"><span id="weekly-reset" class="muted">重置时间未知</span><span id="credit-summary"><strong id="credit-count">重置机会未知</strong><span id="credit-suffix" hidden> 次重置机会</span> <button id="credit-button" type="button" hidden>查看</button></span></div>
    </div>
    <div id="quota-hint" class="quota-hint" hidden></div>
    <div id="last-updated" class="last-updated muted" hidden></div>
  </div>`;
  document.getElementById('credit-button').addEventListener('click', async () => {
    await invoke('toggle_credit');
    render();
  });
} else if (view === 'credit') {
  app.innerHTML = '<div class="card credit-card" id="credit-list"></div>';
} else {
  app.innerHTML = `<div class="menu-card">
    <button id="topmost" type="button">置顶模式 <span id="topmost-check">✓</span></button>
    <button id="settings" type="button">设置…</button>
    <button id="exit" type="button">退出</button>
  </div>`;
  const menuAction = (id, command) => document.getElementById(id).addEventListener('click', async () => {
    const requestId = menuRequestId;
    try { await invoke(command); } finally { await invoke('hide_menu', { requestId }); }
  });
  menuAction('settings', 'open_settings');
  menuAction('topmost', 'toggle_topmost');
  document.getElementById('exit').addEventListener('click', () => invoke('exit_app'));
}

function percent(value) { return value == null ? '--' : `${Math.round(value)}`; }
function renderProgress(track, fill, value) {
  const amount=Number.isFinite(value) ? Math.max(0,Math.min(100,value)) : null;
  track.hidden=amount == null;
  fill.style.width=amount == null ? '' : `${amount}%`;
  if (amount == null) track.removeAttribute('aria-valuenow');
  else track.setAttribute('aria-valuenow',amount);
}
function expiry(epoch) {
  const date = new Date(epoch * 1000);
  return `${date.getMonth() + 1}/${date.getDate()} ${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')} 到期`;
}

async function renderState() {
  const state = await invoke('get_state');
  topmost = state.topmost;
  document.documentElement.dataset.topmost = String(!!topmost);
  menuRequestId = state.menuRequestId;
  themeChoice = state.theme;
  applyTheme();
  if (view === 'capsule') {
    if (state.defaultCursor) app.querySelector('.capsule').style.cursor = 'default';
    document.getElementById('percent').textContent = state.capsule.replace(/%$/, '');
    document.getElementById('capsule-unit').hidden = !topmost || !/%$/.test(state.capsule);
    app.querySelector('.capsule').dataset.band=state.progressBand || 'unknown';
    app.querySelector('.capsule').dataset.freshness=state.freshness;
    const quotaStatus=state.freshness==='stale'?'显示上次读取的额度，数据待更新':state.freshness==='unavailable'?'暂时无法读取额度':'';
    const hintLevel = ['notice', 'urgent'].includes(state.hintLevel) ? state.hintLevel : 'none';
    document.getElementById('hint-dot').dataset.level = hintLevel;
    app.querySelector('.capsule').setAttribute('aria-label', [`${state.quotaMode === 'weekly' ? '本周' : state.quotaMode === 'five-hour' ? '五小时' : ''}剩余额度 ${state.capsule}`, quotaStatus, ...(state.hintMessages || [])].filter(Boolean).join('，'));
    window.BadgeGlass?.alignNumber(document.getElementById('percent'));
  } else if (view === 'detail') {
    app.querySelector('.detail-card').dataset.constrained=String(!!state.detailConstrained);
    renderedCreditHint = state.creditHint || null;
    renderedDetailSession = state.detailSession || 0;
    const weeklyOnly=state.quotaMode === 'weekly';
    app.querySelector('.detail-card').dataset.mode=state.quotaMode;
    const primary=weeklyOnly ? state.weekly : state.fiveHour;
    const blocked=!weeklyOnly && state.weeklyExhausted;
    document.getElementById('quota-label').textContent=weeklyOnly ? '本周剩余' : state.quotaMode === 'none' ? '额度' : '5 小时';
    document.getElementById('weekly-row').hidden=weeklyOnly || state.weekly == null;
    document.getElementById('weekly-reset').hidden=state.weekly == null;
    document.getElementById('five-reset').hidden=weeklyOnly && state.freshness === 'fresh';
    const plan=document.getElementById('plan-label'); plan.textContent=state.planLabel || ''; plan.hidden=!plan.textContent;
    document.getElementById('five-value').textContent = percent(primary);
    document.getElementById('five-unit').hidden=primary == null;
    document.getElementById('five-note').textContent = blocked ? '（暂不可用）' : '';
    document.getElementById('five-reset').textContent = blocked
      ? '本周额度已用完，5小时额度暂不可用'
      : state.freshness === 'unavailable' ? (state.quotaStatus || '暂时无法读取额度')
      : `${weeklyOnly ? state.weekReset : state.fiveReset}${state.freshness === 'stale' ? ' · 数据待更新' : ''}`;
    document.getElementById('five-reset').classList.toggle('warning', blocked);
    const hint = document.getElementById('quota-hint');
    hint.textContent = (state.hintMessages || []).join('\n');
    hint.hidden = !hint.textContent;
    hint.dataset.level = state.hintLevel || 'none';
    hint.dataset.credit = String((state.hintMessages || []).some(message => message.includes('重置卡')));
    const updated = document.getElementById('last-updated');
    updated.hidden = !state.fetchedAt || !['stale', 'unavailable'].includes(state.freshness);
    if (state.fetchedAt) {
      const date = new Date(state.fetchedAt * 1000);
      updated.textContent = `上次成功更新 ${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
    }
    const fill = document.getElementById('fill');
    const primaryTrack=document.getElementById('primary-track');
    primaryTrack.setAttribute('aria-label',weeklyOnly ? '本周剩余额度' : '5 小时剩余额度');
    renderProgress(primaryTrack,fill,primary);
    fill.dataset.band = blocked ? 'blocked' : state.progressBand;
    document.getElementById('five-percent').dataset.band = fill.dataset.band || 'unknown';
    const weeklyFill=document.getElementById('weekly-fill');
    renderProgress(document.getElementById('weekly-track'),weeklyFill,weeklyOnly ? null : state.weekly);
    weeklyFill.dataset.band = !Number.isFinite(state.weekly) ? 'unknown' : state.weekly < 20 ? 'orange' : state.weekly < 40 ? 'yellow' : 'green';
    document.getElementById('weekly-percent').dataset.band = weeklyFill.dataset.band;
    document.getElementById('weekly-percent').hidden=state.weekly == null;
    document.getElementById('week-value').textContent = percent(state.weekly);
    document.getElementById('weekly-reset').textContent = state.weekReset;
    document.getElementById('credit-count').textContent = state.creditCount == null ? '重置机会未知' : state.creditCount;
    document.getElementById('credit-suffix').hidden = state.creditCount == null;
    const button = document.getElementById('credit-button');
    button.hidden = state.credits.length === 0;
    button.textContent = state.creditOpen ? '收起' : '查看';
  } else if (view === 'credit') {
    const list = document.getElementById('credit-list');
    list.replaceChildren(...state.credits.map((credit, index) => {
      const row = document.createElement('div');
      row.className = 'credit-row';
      const label = document.createElement('span');
      label.className = 'muted';
      label.textContent = `第 ${index + 1} 次`;
      const time = document.createElement('span');
      time.textContent = expiry(credit.expiresAt);
      row.append(label, time);
      return row;
    }));
  } else {
    document.getElementById('topmost-check').hidden = !state.topmost;
  }
}

async function render() {
  renderAgain = true;
  if (rendering) return;
  rendering = true;
  try {
    do { renderAgain = false; await renderState(); } while (renderAgain);
    reportContent();
    if (!readyReported) {
      sendReady();
      reportLayout();
    }
  } catch (error) { console.error(error); }
  finally { rendering = false; }
}
let nativePressed = null;
window.__TAURI__.event.listen(`native-input-${view}`, async ({ payload: input }) => {
  window.BadgeLiquid?.handleInput(input);
  if (view === 'capsule') {
    if (input.kind === 'down') await invoke('start_drag');
    else if (input.kind === 'up' || input.kind === 'cancel') await invoke('stop_drag');
    else if (input.kind === 'double') await invoke('reset_position', { fromCapsule: true });
    else if (input.kind === 'right') await invoke('open_capsule_menu');
    else if (input.kind === 'wheel') await invoke('cycle_theme', { delta: input.delta });
    return;
  }
  const button = input.kind === 'leave' ? null : document.elementFromPoint(input.x, input.y)?.closest('button');
  if (input.kind === 'move' || input.kind === 'leave') {
    for (const item of document.querySelectorAll('button')) item.classList.toggle('native-hover', item === button);
    return;
  }
  if (input.kind === 'down') nativePressed = button || null;
  else if (input.kind === 'up') {
    if (button && button === nativePressed) button.click();
    nativePressed = null;
  } else if (input.kind === 'cancel') nativePressed = null;
  else if (input.kind === 'wheel') {
    const card = app.querySelector('.card') || app.querySelector('.menu-card');
    if (card) card.scrollTop -= input.delta;
  }
});
window.__TAURI__.event.listen('state-updated', render).then(render);
window.__TAURI__.event.listen('retry-ready', () => { readyReported=false; render(); });
