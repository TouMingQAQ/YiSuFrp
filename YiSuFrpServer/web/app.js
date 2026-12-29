"use strict";
const $ = (id) => document.getElementById(id);
let state,
  action,
  busy = false,
  seq = 0;
let noticeTimer;
function notice(text, error = false) {
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => ($("notice").hidden = true), error ? 8000 : 4200);
  $("notice").textContent = text;
  $("notice").className = error ? "error" : "";
  $("notice").hidden = false;
}
async function request(path, body) {
  const res = await fetch(
    "/admin/api/" + path,
    body
      ? {
          method: "POST",
          headers: { "X-YiSu": "1", "Content-Type": "application/json" },
          body: JSON.stringify(body),
        }
      : {},
  );
  if (res.status === 401) {
    location.replace("/admin/login");
    throw new Error("请重新登录");
  }
  if (!res.ok) throw new Error((await res.text()).trim() || "请求失败");
  return res.status === 204 ? null : res.json();
}
function row(id, values) {
  const tbody = $(id),
    r = tbody.insertRow(),
    heads = tbody.closest("table").querySelectorAll("th");
  values.forEach((v, i) => {
    const c = r.insertCell();
    c.dataset.label = heads[i].textContent;
    c.textContent = v;
  });
  return r;
}
function duration(since) {
  const n = Math.max(0, Math.floor((Date.now() - new Date(since)) / 1000));
  return [Math.floor(n / 3600), Math.floor(n / 60) % 60, n % 60]
    .map((x) => String(x).padStart(2, "0"))
    .join(":");
}
const statusLabels = { ready: "运行中", starting: "启动中", paused: "已暂停", error: "服务异常" };
let editing;
function routeHint() {
  const info = $("route-info");
  info.textContent = {
    V2RAY: "填写免密 SOCKS5 服务（如 v2rayN 的 10808 端口），支持 TCP 和 UDP。建议本地端口用 20001，避免与客户端代理冲突。授权后可在客户端复制本地订阅链接。",
    UDP: "转发到指定 UDP 服务。数据报通过现有加密隧道传输，无需额外开放公网 UDP 端口。",
  }[$("route-kind").value] ?? "";
  info.hidden = !info.textContent;
}
$("route-kind").onchange = routeHint;
function editRoute(m) {
  if (busy) return;
  editing = m?.id;
  $("route-title").textContent = m ? "编辑映射" : "添加映射";
  $("route-name").value = m?.name ?? "";
  $("route-kind").value = m?.kind ?? "HTTP";
  routeHint();
  $("route-host").value = m?.host ?? "";
  $("route-target").value = m?.targetPort ?? "";
  $("route-local").value = m?.localPort ?? "";
  $("route-enabled").checked = m?.enabled ?? true;
  $("route-error").textContent = "";
  $("route-dialog").showModal();
}
$("route-cancel").onclick = () => $("route-dialog").close();
$("new-route").onclick = () => editRoute();
$("route-form").onsubmit = async (e) => {
  e.preventDefault();
  if (busy) return;
  const m = {
    id: editing,
    name: $("route-name").value.trim(),
    kind: $("route-kind").value,
    host: $("route-host").value.trim(),
    targetPort: Number($("route-target").value),
    localPort: Number($("route-local").value),
    enabled: $("route-enabled").checked,
  };
  busy = true;
  ++seq;
  $("route-save").disabled = true;
  try {
    await request("mapping", m);
    $("route-dialog").close();
    notice(editing ? "映射已更新" : "映射已添加，请在账号管理中授予访问权限。");
  } catch (e) {
    $("route-error").textContent = e.message;
  } finally {
    busy = false;
    $("route-save").disabled = false;
    await refresh();
  }
};
function badge(cell, state) {
  const label = document.createElement("span");
  label.className = "tag";
  label.dataset.state = state;
  label.textContent = cell.textContent;
  cell.replaceChildren(label);
}
function renderRoutes(s) {
  $("routes").replaceChildren();
  $("no-routes").hidden = !!s.mappings.length;
  for (const m of s.mappings) {
    const host = m.host.includes(":") ? "[" + m.host + "]" : m.host;
    const r = row("routes", [
      m.name,
      host + ":" + m.targetPort,
      m.localPort,
      m.enabled ? statusLabels[m.status] : "已停用",
      "",
    ]);
    const kind = document.createElement("span");
    kind.className = "protocol";
    kind.textContent = m.kind;
    r.cells[1].prepend(kind);
    badge(r.cells[3], m.enabled ? m.status : "disabled");
    for (const [text, fn] of [
      ["编辑", () => editRoute(m)],
      [m.enabled ? "停用" : "启用", () => show("toggle", m)],
      ["删除", () => show("remove-mapping", m)],
    ]) {
      const b = document.createElement("button");
      b.textContent = text;
      b.onclick = fn;
      r.cells[4].append(b);
    }
  }
}
function renderListen(info) {
  const on = info.desired === "0.0.0.0",
    pending = info.desired !== info.actual;
  $("listen-toggle").disabled = busy;
  $("listen-toggle").setAttribute("aria-checked", String(on));
  $("listen-state").dataset.pending = String(pending);
  $("listen-state").textContent = pending
    ? info.docker
      ? "等待 Docker 重建"
      : "监听异常"
    : on
      ? "全部 IPv4 网卡"
      : "仅本机";
  const current =
    (info.docker ? "Docker 发布" : "正在监听") + " " + (info.actual || "未绑定") + ":" + info.port;
  $("listen-info").textContent =
    pending && info.docker
      ? current +
        "，已请求 " +
        info.desired +
        "。" +
        (info.listening ? "" : "业务入口已临时关闭。") +
        "如未自动切换，请在宿主机运行 apply-listen.ps1。"
      : current + " · 仅影响隧道，管理后台保持本机访问";
}
$("listen-toggle").onclick = () => {
  if (busy || !state) return;
  const info = state.listen,
    enable = info.desired !== "0.0.0.0";
  const listen = enable ? "0.0.0.0" : "127.0.0.1";
  const cancel = info.actual === listen;
  action = { type: "listen", listen };
  $("confirm").hidden = false;
  $("form-error").textContent = "";
  $("confirm").classList.remove("danger");
  $("heading").textContent = cancel
    ? "撤销待应用的修改"
    : enable
      ? "允许外部连接？"
      : "切换为仅本机？";
  $("confirm").textContent = cancel ? "撤销修改" : enable ? "允许外部连接" : "仅本机";
  $("input").hidden = $("access").hidden = true;
  $("name").required = false;
  $("warning").textContent =
    (cancel
      ? enable
        ? "将立即恢复全部 IPv4 网卡的接入。"
        : "将继续只允许本机接入。"
      : enable
        ? "TCP " +
          info.port +
          " 将监听全部 IPv4 网卡。任何网络可达的设备都能尝试连接，请检查防火墙。"
        : "将停止外部访问。") +
    (cancel
      ? ""
      : info.docker
        ? " Docker 重建容器后生效，期间隧道会中断，后台需重新登录。"
        : " 切换时会断开现有连接。") +
    " 管理后台端口不变。";
  $("modal").showModal();
};
async function refresh() {
  const n = ++seq;
  try {
    const s = await request("status");
    if (n !== seq) return;
    state = s;
    renderListen(s.listen);
    $("updated").textContent = "上次更新 " + new Date().toLocaleTimeString("zh-CN");
    $("status").textContent = statusLabels[s.status];
    $("status").parentElement.dataset.state = s.status;
    $("address").textContent = s.endpoint;
    $("target").textContent =
      s.mappings.filter((m) => m.status === "ready").length + " / " + s.mappings.length;
    $("count").textContent = s.accounts.length;
    $("online").textContent = s.connections.length;
    $("pause").textContent = s.paused ? "恢复隧道" : "暂停隧道";
    $("new-route").disabled = $("add").disabled = $("pause").disabled = busy;
    $("offline").hidden = !!s.connections.length;
    $("empty").hidden = !!s.accounts.length;
    renderRoutes(s);
    $("connections").replaceChildren();
    $("rows").replaceChildren();
    for (const c of s.connections)
      row("connections", [
        c.name,
        c.mappings.join("、") || "—",
        c.ip,
        c.port,
        new Date(c.since).toLocaleString("zh-CN", { hour12: false }),
        duration(c.since),
      ]);
    for (const a of s.accounts) {
      const status = a.online
        ? "在线 · " + a.online
        : new Date(a.expires) < new Date()
          ? "已过期"
          : a.legacy
            ? "旧版配置"
            : "离线";
      const titles = s.mappings.filter((m) => a.grants?.includes(m.id)).map((m) => m.name);
      const r = row("rows", [
        a.name,
        status,
        titles.join("、") || "未授权",
        new Date(a.expires).toLocaleDateString("zh-CN"),
        "",
      ]);
      badge(r.cells[1], a.online ? "ready" : status === "已过期" ? "error" : "disabled");
      for (const [type, label] of [
        ["edit", "编辑"],
        ["token", "查看令牌"],
        ["reset", "重置令牌"],
        ["delete", "删除"],
      ]) {
        const b = document.createElement("button");
        b.textContent = label;
        b.onclick = () => show(type, a);
        r.cells[4].append(b);
      }
    }
  } catch (e) {
    if (n !== seq) return;
    $("listen-toggle").disabled = true;
    $("updated").textContent = e.message;
    $("status").textContent = "后台连接中断";
    $("status").parentElement.dataset.state = "error";
    $("new-route").disabled = $("add").disabled = $("pause").disabled = true;
    for (const id of ["connections", "routes", "rows"]) $(id).replaceChildren();
    for (const id of ["target", "online", "count", "address"]) $(id).textContent = "—";
    for (const id of ["offline", "no-routes", "empty"]) $(id).hidden = true;
    $("listen-state").textContent = "未知";
    $("listen-info").textContent = "等待重新连接管理后台…";
  }
}
function show(type, a) {
  if (busy) return;
  action = { type, item: a, id: a?.id, paused: !state.paused };
  const title = {
    toggle: a?.enabled ? "停用映射" : "启用映射",
    "remove-mapping": "删除映射",
    create: "添加账号",
    edit: "编辑账号",
    token: "查看当前令牌",
    reset: "重置令牌",
    delete: "删除账号",
    pause: state.paused ? "恢复隧道" : "暂停隧道",
  }[type];
  $("form-error").textContent = "";
  $("confirm").classList.toggle("danger", ["delete", "remove-mapping", "reset"].includes(type));
  $("heading").textContent = title;
  const viewing = type === "token";
  $("confirm").hidden = viewing && !a.tokenReady;
  $("verify").hidden = $("admin-password").disabled = !viewing || !a.tokenReady;
  $("cancel").textContent = $("confirm").hidden ? "关闭" : "取消";
  $("confirm").textContent = type === "edit" ? "保存" : title;
  $("input").hidden = !["create", "edit"].includes(type);
  $("name").required = !$("input").hidden;
  $("name").value = a?.name || "";
  $("access").hidden = $("input").hidden;
  $("grants").replaceChildren();
  if (!$("input").hidden) {
    for (const m of state.mappings) {
      const label = document.createElement("label"),
        c = document.createElement("input");
      label.className = "check";
      c.type = "checkbox";
      c.value = m.id;
      c.checked = !!a?.grants?.includes(m.id);
      label.append(c, m.name + " · " + m.targetPort + (m.enabled ? "" : "（已停用）"));
      $("grants").append(label);
    }
    if (!state.mappings.length) $("grants").textContent = "暂无映射";
  }
  $("warning").textContent = {
    toggle: a?.enabled ? "将断开「" + a.name + "」的所有连接。" : "将启动「" + a?.name + "」。",
    "remove-mapping": "将删除「" + a?.name + "」并移除所有相关授权。",
    create: "创建后将自动生成令牌，有效期一年。",
    edit: "取消授权会立即断开对应映射，其他映射继续运行。",
    token: a?.legacy
      ? "此账号使用旧版配置，没有可查看的令牌。"
      : a?.tokenReady
        ? "验证管理员身份后，即可查看「" + a.name + "」的令牌。查看不会断开连接或更改令牌。"
        : new Date(a?.expires) < new Date()
          ? "旧版仅保存了摘要，此令牌已过期。请重置令牌后再分发。"
          : "旧版仅保存了令牌摘要。「" + a?.name + "」下次用原令牌成功登录后即可查看，无需重置。",
    reset: "“" + a?.name + "”的旧凭据将失效，该账号的所有连接将立即断开。",
    delete: "将删除“" + a?.name + "”并断开该账号的所有连接。此操作无法撤销。",
    pause: state.paused ? "将恢复接入服务。" : "将断开所有连接，保留账号。",
  }[type];
  $("modal").showModal();
  if (!$("verify").hidden) $("admin-password").focus();
}
$("modal").onclose = () => {
  $("admin-password").value = "";
  $("verify").hidden = $("admin-password").disabled = true;
  $("cancel").textContent = "取消";
};
$("form").onsubmit = async (e) => {
  e.preventDefault();
  if (busy) return;
  busy = true;
  ++seq;
  $("form-error").textContent = "";
  $("confirm").disabled = true;
  const { type, id, paused, item } = action;
  try {
    if (type === "token") {
      if (!item.tokenReady) return;
      const pending = request("token", { id, password: $("admin-password").value });
      $("admin-password").value = "";
      const result = await pending;
      if (!$("modal").open) return;
      $("modal").close();
      displayToken(result.token, "当前令牌 · " + item.name);
      return;
    }
    if (type === "listen") {
      await request("listen", { listen: action.listen });
      $("modal").close();
      notice("监听设置已保存。");
      return;
    }
    const grants = [...$("grants").querySelectorAll("input:checked")].map((c) => c.value);
    const result =
      type === "toggle"
        ? await request("mapping", { ...item, enabled: !item.enabled })
        : await request(type, { id, paused, name: $("name").value.trim(), grants });
    $("modal").close();
    $("notice").hidden = true;
    if (result?.token) {
      displayToken(result.token, "账号令牌已生成");
    } else if (type === "toggle" || type === "remove-mapping") notice("映射已更新");
    else
      notice(
        type === "pause"
          ? paused
            ? "隧道已暂停"
            : "正在恢复隧道"
          : type === "edit"
            ? "账号已更新"
            : "账号已删除",
      );
  } catch (e) {
    if (type === "token") $("admin-password").focus();
    if ($("modal").open) $("form-error").textContent = e.message;
    else notice(e.message, true);
  } finally {
    busy = false;
    $("confirm").disabled = false;
    await refresh();
  }
};
let tokenTimer;
function displayToken(token, title) {
  $("issued-title").textContent = title;
  $("token").value = token;
  $("copy").textContent = "复制令牌";
  $("issued").showModal();
  tokenTimer = setTimeout(() => $("issued").close(), 60000);
}
$("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("token").value);
    $("copy").textContent = "已复制";
  } catch {
    $("token").select();
    $("copy").textContent = "请手动复制";
  }
};
$("issued").onclose = () => {
  clearTimeout(tokenTimer);
  $("token").value = "";
};
window.addEventListener("pagehide", () => {
  $("admin-password").value = $("token").value = "";
  $("modal").close();
  $("issued").close();
});
$("done").onclick = () => {
  $("token").value = "";
  $("issued").close();
};
$("add").onclick = () => show("create");
$("pause").onclick = () => show("pause");
$("cancel").onclick = () => $("modal").close();
$("reload").onclick = refresh;
refresh();
setInterval(() => {
  if (!busy && !document.querySelector("dialog[open]")) refresh();
}, 3000);

$("logout").onclick = async () => {
  $("logout").disabled = true;
  try {
    const res = await fetch("/admin/logout", { method: "POST", headers: { "X-YiSu": "1" } });
    if (!res.ok) throw new Error();
    location.replace("/admin/login");
  } catch {
    notice("退出失败，请检查网络后重试。", true);
    $("logout").disabled = false;
  }
};
window.addEventListener("pageshow", (event) => {
  if (event.persisted) location.reload();
});
