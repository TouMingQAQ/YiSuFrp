package main

import (
	"errors"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"unicode/utf8"
)

const legacyID = "home-web"

// Provider credentials are persisted, but never included in admin responses.
type Mapping struct {
	ID, Name, Host, Kind  string
	TargetPort, LocalPort int
	Enabled               bool
	Token, Secret         string
}

type mappingInput struct {
	ID, Name, Host, Kind  string
	TargetPort, LocalPort int
	Enabled               bool
}

var safeMappingID = regexp.MustCompile("^(home-web|map-[0-9a-f]{20})$")
var safeKey = regexp.MustCompile("^[0-9a-f]{64}$")

func validKind(kind string) bool {
	return kind == "HTTP" || kind == "TCP" || kind == "UDP" || kind == "V2RAY"
}

// Persisted IDs become directory names and TOML fields. Validate before use.
func (s State) validMappings() bool {
	if len(s.Mappings) > 32 {
		return false
	}
	ids := make(map[string]bool)
	for _, m := range s.Mappings {
		if !safeMappingID.MatchString(m.ID) || ids[m.ID] || !safeKey.MatchString(m.Token) || !safeKey.MatchString(m.Secret) || m.LocalPort < 1024 || m.LocalPort > 65535 || !validKind(m.Kind) {
			return false
		}
		if _, _, err := target(net.JoinHostPort(m.Host, strconv.Itoa(m.TargetPort))); err != nil {
			return false
		}
		ids[m.ID] = true
	}
	return true
}

func (s *State) migrate(initialTarget string, entryPort int) error {
	if s.Mappings != nil {
		return nil
	}
	// An empty slice records that initialization has completed, even with no routes.
	if initialTarget == "" {
		s.Mappings = []Mapping{}
		return s.save()
	}
	dst, port, err := target(initialTarget)
	if err != nil {
		return err
	}
	if port == entryPort {
		return errors.New("目标端口与 FRP 入口重复")
	}
	s.Mappings = []Mapping{{legacyID, "默认网站", dst, "HTTP", port, 18080, true, s.Token, s.Secret}}
	for i := range s.Devices {
		s.Devices[i].Grants = []string{legacyID}
	}
	return s.save()
}

func (s State) mapping(id string) *Mapping {
	for i := range s.Mappings {
		if s.Mappings[i].ID == id {
			return &s.Mappings[i]
		}
	}
	return nil
}

func (s State) allowed(device, id string) bool {
	m := s.mapping(id)
	if s.Paused || m == nil || !m.Enabled {
		return false
	}
	for _, d := range s.Devices {
		if d.ID == device {
			return slices.Contains(d.Grants, id)
		}
	}
	return false
}

func (s *State) changeMapping(in mappingInput, remove bool, public int) error {
	s.Mappings = slices.Clone(s.Mappings)
	m := s.mapping(in.ID)
	if in.ID != "" && m == nil {
		return errors.New("映射不存在")
	}
	if remove {
		if m == nil {
			return errors.New("请选择映射")
		}
		s.Mappings = slices.DeleteFunc(s.Mappings, func(v Mapping) bool { return v.ID == in.ID })
		for i, d := range s.Devices {
			s.Devices[i].Grants = slices.DeleteFunc(slices.Clone(d.Grants), func(id string) bool { return id == in.ID })
		}
		return nil
	}
	in.Name = strings.TrimSpace(in.Name)
	in.Host = strings.TrimSpace(in.Host)
	if in.Name == "" || utf8.RuneCountInString(in.Name) > 32 || strings.ContainsAny(in.Name, "\r\n\t") {
		return errors.New("映射名称应为 1 至 32 个字符")
	}
	if !validKind(in.Kind) {
		return errors.New("请选择 HTTP、TCP、UDP 或 V2RAY")
	}
	if _, _, err := target(net.JoinHostPort(in.Host, strconv.Itoa(in.TargetPort))); err != nil || in.TargetPort == public {
		return errors.New("目标地址无效或端口受限")
	}
	if in.LocalPort < 1024 || in.LocalPort > 65535 {
		return errors.New("建议端口应在 1024 至 65535 之间")
	}
	for _, other := range s.Mappings {
		if other.ID == in.ID {
			continue
		}
		if strings.EqualFold(other.Name, in.Name) {
			return errors.New("映射名称已存在")
		}
		if other.LocalPort == in.LocalPort {
			return errors.New("建议端口与其他映射重复")
		}
	}
	if m == nil {
		if len(s.Mappings) >= 32 {
			return errors.New("最多支持 32 条映射")
		}
		s.Mappings = append(s.Mappings, Mapping{ID: "map-" + random(10), Token: random(32), Secret: random(32)})
		m = &s.Mappings[len(s.Mappings)-1]
	}
	m.Name, m.Host, m.Kind, m.TargetPort, m.LocalPort, m.Enabled = in.Name, in.Host, in.Kind, in.TargetPort, in.LocalPort, in.Enabled
	return nil
}

// Each proxy lives in its own private FRP instance. The public gateway binds
// the authenticated leaf to one specific instance before forwarding any bytes.
func (a *App) reconcile() {
	if a.routes == nil {
		a.routes = make(map[string]*Tunnel)
	}
	for id, t := range a.routes {
		m := a.state.mapping(id)
		if !a.state.Paused && m != nil && m.Enabled && t.kind == m.Kind && t.target == m.Host && t.targetPort == m.TargetPort {
			continue
		}
		for c, v := range a.sessions {
			delete(v.Keys, id)
			if v.Mapping == id {
				c.Close()
			}
		}
		t.stop()
		if t.dir != "" {
			for _, file := range []string{"home.toml", "frps.toml", "server.crt", "server.key", "clients.crt", "server-ca.crt", "provider.crt", "provider.key"} {
				os.Remove(filepath.Join(t.dir, file))
			}
			os.Remove(t.dir)
		}
		delete(a.routes, id)
	}
	for c, v := range a.sessions {
		if v.Mapping != "" && !a.state.allowed(v.ID, v.Mapping) {
			c.Close()
		}
		for id := range v.Keys {
			if !a.state.allowed(v.ID, id) {
				delete(v.Keys, id)
			}
		}
	}
	if a.state.Paused {
		return
	}
	for _, m := range a.state.Mappings {
		if !m.Enabled || a.routes[m.ID] != nil {
			continue
		}
		t := &Tunnel{kind: m.Kind, bin: a.bin, proxy: m.ID, dir: filepath.Join("routes", m.ID), target: m.Host, targetPort: m.TargetPort}
		a.routes[m.ID] = t
		ln, err := net.Listen("tcp4", "127.0.0.1:0")
		if err != nil {
			t.status.Store("error")
			continue
		}
		t.internal = ln.Addr().(*net.TCPAddr).Port
		ln.Close()
		s := a.state
		s.Token, s.Secret = m.Token, m.Secret
		if t.apply(s) != nil {
			t.status.Store("error")
		}
	}
}

func (a *App) stopRoutes() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.closeEntrance()
	for _, t := range a.routes {
		t.stop()
	}
}

func (a *App) routeState(m Mapping) string {
	if a.state.Paused || !m.Enabled {
		return "paused"
	}
	if t := a.routes[m.ID]; t != nil {
		if v, ok := t.status.Load().(string); ok {
			return v
		}
	}
	return "error"
}

func (a *App) mappingStatus() ([]map[string]any, string) {
	rows := make([]map[string]any, 0, len(a.state.Mappings))
	status := "ready"
	for _, m := range a.state.Mappings {
		st := a.routeState(m)
		if st == "error" || (st == "starting" && status == "ready") {
			status = st
		}
		rows = append(rows, map[string]any{"id": m.ID, "name": m.Name, "host": m.Host, "kind": m.Kind, "targetPort": m.TargetPort, "localPort": m.LocalPort, "enabled": m.Enabled, "status": st})
	}
	if a.state.Paused {
		status = "paused"
	}
	return rows, status
}

func (a *App) saveMapping(w http.ResponseWriter, s State, in mappingInput, remove bool) {
	if err := s.changeMapping(in, remove, a.port); err != nil {
		http.Error(w, err.Error(), 400)
		return
	}
	if s.save() != nil {
		http.Error(w, "保存映射失败", 500)
		return
	}
	a.state = s
	a.reconcile()
	w.WriteHeader(http.StatusNoContent)
}
