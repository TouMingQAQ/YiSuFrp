package main

import (
	"crypto/subtle"
	"encoding/json"
	"net/http"
	"strings"
	"sync"
	"time"
)

const (
	cookieName  = "yisufrp_admin"
	sessionLife = 8 * time.Hour
)

type adminSessions struct {
	mu      sync.Mutex
	expires map[string]time.Time
}

func (s *adminSessions) valid(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	if time.Now().Before(s.expires[id]) {
		return true
	}
	delete(s.expires, id)
	return false
}

func (s *adminSessions) replace(old string, login bool) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.expires, old)
	if !login {
		return ""
	}
	if s.expires == nil {
		s.expires = make(map[string]time.Time)
	}
	now := time.Now()
	oldest := ""
	for key, until := range s.expires {
		if !now.Before(until) {
			delete(s.expires, key)
			continue
		}
		if oldest == "" || until.Before(s.expires[oldest]) {
			oldest = key
		}
	}
	if len(s.expires) >= 32 {
		delete(s.expires, oldest)
	}
	id := random(32)
	s.expires[id] = now.Add(sessionLife)
	return id
}

func (a *App) credentials(user, password string) bool {
	return user == "admin" && subtle.ConstantTimeCompare([]byte(password), []byte(a.password)) == 1
}

func sameOriginPost(r *http.Request) bool {
	origin := r.Header.Get("Origin")
	scheme := "http://"
	if r.TLS != nil {
		scheme = "https://"
	}
	return r.Method == http.MethodPost && r.Header.Get("X-YiSu") == "1" && (origin == "" || origin == scheme+r.Host)
}

func (a *App) changeSession(w http.ResponseWriter, r *http.Request, id string) {
	if !sameOriginPost(r) {
		http.Error(w, "请求被拒绝", 403)
		return
	}
	login := r.URL.Path == "/admin/login"
	if login {
		var in struct{ Username, Password string }
		if json.NewDecoder(http.MaxBytesReader(w, r.Body, 8192)).Decode(&in) != nil {
			http.Error(w, "登录请求格式错误", 400)
			return
		}
		if !a.credentials(in.Username, in.Password) {
			http.Error(w, "账号或密码错误，请重新输入。", 401)
			return
		}
	}
	value := a.admin.replace(id, login)
	// Scope the browser credential to the console, away from normal local web requests.
	cookie := &http.Cookie{Name: cookieName, Value: value, Path: "/admin/", HttpOnly: true, Secure: r.TLS != nil, SameSite: http.SameSiteStrictMode}
	if !login {
		cookie.MaxAge = -1
	}
	http.SetCookie(w, cookie)
	w.WriteHeader(http.StatusNoContent)
}

func asset(w http.ResponseWriter, r *http.Request, name, mime string) {
	b, err := web.ReadFile("web/" + name)
	if err != nil {
		http.NotFound(w, r)
		return
	}
	if strings.HasPrefix(mime, "text/") {
		mime += "; charset=utf-8"
	}
	w.Header().Set("Content-Type", mime)
	w.Write(b)
}

// Allow unauthenticated access only to the assets needed by the login screen.
func themeAsset(w http.ResponseWriter, r *http.Request) bool {
	switch r.URL.Path {
	case "/style.css":
		asset(w, r, "style.css", "text/css")
	case "/icon.png":
		asset(w, r, "icon.png", "image/png")
	case "/server.webp":
		asset(w, r, "server.webp", "image/webp")
	default:
		return false
	}
	return true
}

// Browser access and programmatic access share the same authenticated API.
// Explicit Basic credentials are supported only on the original API routes.
// Never issue a WWW-Authenticate challenge, which opens the native browser dialog.
func (a *App) adminRoute(w http.ResponseWriter, r *http.Request) {
	path := r.URL.Path
	if strings.HasPrefix(path, "/api/") {
		user, pw, ok := r.BasicAuth()
		if ok && a.credentials(user, pw) {
			a.api(w, r)
			return
		}
		http.Error(w, "需要管理员登录", 401)
		return
	}
	var id string
	if c, err := r.Cookie(cookieName); err == nil {
		id = c.Value
	}
	if r.Method == http.MethodPost && (path == "/admin/login" || path == "/admin/logout") {
		a.changeSession(w, r, id)
		return
	}
	if r.Method == http.MethodGet {
		if themeAsset(w, r) {
			return
		}
		switch path {
		case "/", "/admin":
			http.Redirect(w, r, "/admin/", http.StatusSeeOther)
			return
		case "/login.js":
			asset(w, r, "login.js", "text/javascript")
			return
		case "/admin/login":
			if a.admin.valid(id) {
				http.Redirect(w, r, "/admin/", http.StatusSeeOther)
				return
			}
			asset(w, r, "login.html", "text/html")
			return
		}
	}
	if !a.admin.valid(id) {
		if path == "/admin/" && r.Method == http.MethodGet {
			http.Redirect(w, r, "/admin/login", http.StatusSeeOther)
			return
		}
		http.Error(w, "登录已过期，请重新登录。", 401)
		return
	}
	if r.Method == http.MethodGet {
		switch path {
		case "/admin/":
			asset(w, r, "index.html", "text/html")
			return
		case "/admin/app.js":
			asset(w, r, "app.js", "text/javascript")
			return
		}
	}
	if strings.HasPrefix(path, "/admin/api/") {
		http.StripPrefix("/admin", http.HandlerFunc(a.api)).ServeHTTP(w, r)
		return
	}
	http.NotFound(w, r)
}
