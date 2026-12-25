package main

import (
	"context"
	"embed"
	"encoding/json"
	"errors"
	"log"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
	"unicode/utf8"
)

const version = "0.0.3"

//go:embed web/index.html web/login.html web/app.js web/login.js web/style.css web/icon.png
var web embed.FS

type App struct {
	entry    entrance
	admin    adminSessions
	mu       sync.Mutex
	sessions map[net.Conn]session
	state    State
	bin      string
	port     int
	routes   map[string]*Tunnel
	password string
}

func env(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}
func validHost(h string) bool {
	return len(h) <= 253 && (net.ParseIP(h) != nil || regexp.MustCompile(`^[a-zA-Z0-9]([a-zA-Z0-9.-]*[a-zA-Z0-9])?$`).MatchString(h))
}
func number(s string) int {
	p, _ := strconv.Atoi(s)
	if p < 1024 || p > 65535 {
		return 0
	}
	return p
}
func target(s string) (string, int, error) {
	h, v, e := net.SplitHostPort(s)
	p, _ := strconv.Atoi(v)
	if e != nil || !validHost(h) || p < 1 || p > 65535 || p == 22 || p == 3389 || p == 7400 {
		return "", 0, errors.New("请设置有效的目标地址，禁止使用管理端口")
	}
	return h, p, nil
}

func (a *App) handle(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Security-Policy", "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
	host := r.Host
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	if host != "127.0.0.1" && host != "localhost" && host != "::1" {
		http.Error(w, "仅限本机管理", 403)
		return
	}
	a.adminRoute(w, r)
}

func (a *App) api(w http.ResponseWriter, r *http.Request) {
	if r.Method == "GET" && r.URL.Path == "/api/status" {
		a.mu.Lock()
		status := a.status()
		a.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(status)
		return
	}
	if !sameOriginPost(r) {
		http.Error(w, "请求被拒绝", 403)
		return
	}
	var in struct {
		mappingInput
		Password string
		Listen   string
		Grants   *[]string
		Paused   *bool
	}
	if json.NewDecoder(http.MaxBytesReader(w, r.Body, 8192)).Decode(&in) != nil {
		http.Error(w, "请求格式错误", 400)
		return
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	s := a.state
	s.Devices = append([]Device(nil), s.Devices...)
	index := -1
	for i := range s.Devices {
		if s.Devices[i].ID == in.ID {
			index = i
			break
		}
	}
	var token string
	var err error
	op := r.URL.Path
	if op == "/api/listen" {
		a.changeListen(w, in.Listen)
		return
	}
	if op == "/api/mapping" || op == "/api/remove-mapping" {
		a.saveMapping(w, s, in.mappingInput, op == "/api/remove-mapping")
		return
	}
	if op == "/api/edit" || op == "/api/reset" || op == "/api/delete" || op == "/api/token" {
		if index < 0 {
			http.Error(w, "账号不存在", 404)
			return
		}
	}
	if op == "/api/create" || op == "/api/edit" {
		if in.Grants != nil {
			seen := map[string]bool{}
			for _, id := range *in.Grants {
				if s.mapping(id) == nil || seen[id] {
					http.Error(w, "映射不存在或重复", 400)
					return
				}
				seen[id] = true
			}
		}
		in.Name = strings.TrimSpace(in.Name)
		if in.Name == "" || utf8.RuneCountInString(in.Name) > 32 || strings.ContainsAny(in.Name, "\r\n\t") {
			http.Error(w, "账号名称需为 1 至 32 个字符", 400)
			return
		}
		for i, d := range s.Devices {
			if (op == "/api/create" || i != index) && strings.EqualFold(in.Name, d.Name) {
				http.Error(w, "账号名称已存在", 409)
				return
			}
		}
	}
	switch op {
	case "/api/token":
		if !a.credentials("admin", in.Password) {
			http.Error(w, "管理员密码不正确，请重新输入。", 403)
			return
		}
		d := s.Devices[index]
		if len(d.Digest) == 0 {
			http.Error(w, "此账号使用旧版配置，没有可查看的令牌。", 409)
			return
		}
		if len(d.SealedToken) == 0 {
			http.Error(w, "旧版仅保存了令牌摘要。用户下次用原令牌成功登录后即可查看。", 409)
			return
		}
		token, err = s.currentToken(d)
		if err != nil {
			http.Error(w, "无法读取令牌，请检查数据目录中的 token-view.key 和状态文件。", 500)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{"token": token})
		return
	case "/api/create":
		if len(s.Devices) >= 64 {
			http.Error(w, "最多支持 64 个账号", 400)
			return
		}
		d := Device{ID: random(10), Name: in.Name}
		if in.Grants != nil {
			d.Grants = slices.Clone(*in.Grants)
		}
		token, err = s.issueToken(&d)
		s.Devices = append(s.Devices, d)
	case "/api/edit":
		s.Devices[index].Name = in.Name
		if in.Grants != nil {
			s.Devices[index].Grants = slices.Clone(*in.Grants)
		}
	case "/api/reset":
		token, err = s.issueToken(&s.Devices[index])
	case "/api/delete":
		s.Devices = append(s.Devices[:index], s.Devices[index+1:]...)
	case "/api/pause":
		if in.Paused == nil {
			http.Error(w, "缺少运行状态", 400)
			return
		}
		s.Paused = *in.Paused
	default:
		http.NotFound(w, r)
		return
	}
	if err != nil {
		http.Error(w, "令牌签发失败，请检查数据目录权限和 token-view.key。", 500)
		return
	}
	if err = s.save(); err != nil {
		http.Error(w, "保存失败，未更新", 500)
		return
	}
	a.state = s
	if op == "/api/delete" || op == "/api/reset" {
		a.disconnect(in.ID)
	}
	if op == "/api/pause" {
		a.disconnect("")
	}
	if op == "/api/pause" || op == "/api/edit" {
		a.reconcile()
	}
	if token != "" {
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{"token": token})
	} else {
		w.WriteHeader(204)
	}
}
func main() {
	if len(os.Args) == 2 && os.Args[1] == "--pending-bind" {
		if err := pendingBind(); err != nil {
			log.Fatal(err)
		}
		return
	}
	exe, err := os.Executable()
	if err != nil {
		log.Fatal(err)
	}
	bin := filepath.Dir(exe)
	ext := ""
	if runtime.GOOS == "windows" {
		ext = ".exe"
	}
	for _, name := range []string{"frps", "frpc"} {
		if _, err = os.Stat(filepath.Join(bin, name+ext)); err != nil {
			log.Fatal(err)
		}
	}
	host := env("YISU_HOST", "127.0.0.1")
	port := number(env("YISU_PORT", "7000"))
	if !validHost(host) || port == 0 || port == 7400 {
		log.Fatal("入口地址或端口无效")
	}
	path := env("YISU_DATA", filepath.Join(bin, "data"))
	if err = os.MkdirAll(path, 0700); err != nil {
		log.Fatal(err)
	}
	if err = os.Chdir(path); err != nil {
		log.Fatal(err)
	}
	password := os.Getenv("YISU_PASSWORD")
	if password == "" {
		b, err := os.ReadFile("admin-password.txt")
		if os.IsNotExist(err) {
			b = []byte(random(16))
			err = os.WriteFile("admin-password.txt", b, 0600)
		}
		if err != nil {
			log.Fatal(err)
		}
		password = strings.TrimSpace(string(b))
		log.Print("管理员密码文件位于数据目录 admin-password.txt")
	}
	if len(password) < 12 {
		log.Fatal("管理密码至少需要 12 字节")
	}
	state, err := loadState(host)
	if err != nil {
		log.Fatal(err)
	}
	if err = state.migrate(os.Getenv("YISU_TARGET"), port); err != nil {
		log.Fatal(err)
	}
	for _, m := range state.Mappings {
		if m.TargetPort == port {
			log.Fatal("目标端口与 FRP 入口重复")
		}
	}
	bind := env("YISU_BIND", loopback)
	if !validBind(bind) {
		log.Fatal("YISU_BIND 必须为 IPv4 回环或 0.0.0.0")
	}
	a := &App{state: state, bin: bin, port: port, password: password, sessions: make(map[net.Conn]session)}
	admin := env("YISU_ADMIN", "127.0.0.1:7400")
	ln, err := net.Listen("tcp", admin)
	if err != nil {
		log.Fatal(err)
	}

	g, err := newGateway(a)
	if err != nil {
		log.Fatal(err)
	}

	published := os.Getenv("YISU_PUBLISHED_BIND")
	if published != "" && state.Listen == published {
		a.state.Listen = ""
		if err := a.state.save(); err != nil {
			log.Fatal(err)
		}
	}
	a.reconcile()
	if err := a.startEntrance(g, bind, published); err != nil {
		a.stopRoutes()
		log.Fatal(err)
	}
	defer a.stopRoutes()
	srv := &http.Server{Handler: http.HandlerFunc(a.handle), ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 10 * time.Second, WriteTimeout: 15 * time.Second, IdleTimeout: 45 * time.Second, MaxHeaderBytes: 16384}
	ctx, cancel := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer cancel()
	log.Printf("YiSuFrp %s 管理后台 %s，用户名 admin", version, admin)
	done := make(chan error, 1)
	go func() { done <- srv.Serve(ln) }()
	select {
	case <-ctx.Done():
	case e := <-done:
		log.Print(e)
	}
	_ = srv.Shutdown(context.Background())
}
