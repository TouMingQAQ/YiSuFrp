"use strict";
const form = document.getElementById("login");
const username = document.getElementById("username");
const password = document.getElementById("password");
const reveal = document.getElementById("reveal");
const submit = document.getElementById("submit");
const error = document.getElementById("login-error");

reveal.onclick = () => {
  const show = password.type === "password";
  password.type = show ? "text" : "password";
  reveal.setAttribute("aria-label", show ? "隐藏密码" : "显示密码");
  reveal.setAttribute("aria-pressed", String(show));
  password.focus();
};
form.oninput = () => {
  error.textContent = "";
};
form.onsubmit = async (event) => {
  event.preventDefault();
  if (submit.disabled) return;
  error.textContent = "";
  submit.disabled = true;
  submit.textContent = "登录中…";
  try {
    const res = await fetch("/admin/login", {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-YiSu": "1" },
      body: JSON.stringify({ username: username.value.trim(), password: password.value }),
    });
    if (res.ok) {
      password.value = "";
      location.replace("/admin/");
      return;
    }
    error.textContent =
      res.status === 401 ? "账号或密码错误，请重新输入。" : "登录失败，请刷新页面后重试。";
    password.select();
  } catch {
    error.textContent = "无法连接服务器，请检查网络后重试。";
  }
  submit.disabled = false;
  submit.textContent = "登录控制台";
};
window.addEventListener("pageshow", (event) => {
  if (event.persisted) location.reload();
});
