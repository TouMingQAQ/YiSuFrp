package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
)

const loopback = "127.0.0.1"
const allIPv4 = "0.0.0.0"

func validBind(v string) bool { return v == loopback || v == allIPv4 }

// published is the host binding supplied by Compose, distinct from the
// container's listener. A request to narrow access must fail closed while
// Docker is still forwarding traffic from all interfaces.
type entrance struct {
	published string
	gateway   *gateway
	active    net.Listener
	peers     map[net.Conn]struct{}
}

func (a *App) actualBind() string {
	if a.entry.published != "" {
		return a.entry.published
	}
	if a.entry.active == nil {
		return ""
	}
	return a.entry.active.Addr().(*net.TCPAddr).IP.String()
}
func (a *App) desiredBind() string {
	if a.state.Listen != "" {
		return a.state.Listen
	}
	return a.actualBind()
}
func (a *App) listenStatus() map[string]any {
	return map[string]any{"actual": a.actualBind(), "desired": a.desiredBind(), "port": a.port,
		"docker": a.entry.published != "", "listening": a.entry.active != nil}
}

// All entrance operations run under App.mu, including handshakes that
// have been accepted but haven't joined the authenticated sessions yet.
func (a *App) closeEntrance() {
	if a.entry.active != nil {
		a.entry.active.Close()
		a.entry.active = nil
	}
	for c := range a.entry.peers {
		c.Close()
	}
	a.disconnect("")
}
func (a *App) openEntrance(addr string) error {
	if !validBind(addr) {
		return errors.New("监听地址无效")
	}
	if a.entry.published != "" {
		if addr == loopback && a.entry.published == allIPv4 {
			return nil
		}
		addr = allIPv4
	}
	ln, err := net.Listen("tcp4", net.JoinHostPort(addr, strconv.Itoa(a.port)))
	if err != nil {
		return err
	}
	a.entry.active = ln
	if a.entry.peers == nil {
		a.entry.peers = make(map[net.Conn]struct{})
	}
	go a.entry.gateway.serve(ln)
	return nil
}
func (a *App) startEntrance(g *gateway, bind, published string) error {
	if !validBind(bind) || published != "" && !validBind(published) || a.state.Listen != "" && !validBind(a.state.Listen) {
		return errors.New("入口监听范围无效")
	}
	a.entry.gateway = g
	a.entry.published = published
	if published != "" {
		bind = published
	}
	if a.state.Listen != "" {
		bind = a.state.Listen
	}
	return a.openEntrance(bind)
}

func (a *App) changeListen(w http.ResponseWriter, requested string) {
	if !validBind(requested) || a.entry.gateway == nil {
		http.Error(w, "请选择仅本机或全部 IPv4 网卡", 400)
		return
	}
	s := a.state
	s.Listen = requested
	previous := a.actualBind()
	docker := a.entry.published != ""
	// Keep an explicit cancellation until the next matching startup. If
	// Compose is already recreating the container, a cancelled expansion
	// must still block the new wildcard listener.
	if docker && requested == previous && a.state.Listen == "" {
		s.Listen = ""
	}
	if err := s.save(); err != nil {
		http.Error(w, "保存监听设置失败", 500)
		return
	}
	if docker {
		if requested == loopback && previous == allIPv4 {
			a.closeEntrance()
		}
		if requested == allIPv4 && a.entry.active == nil {
			if err := a.openEntrance(requested); err != nil {
				a.state = s
				http.Error(w, "入口恢复失败，请检查端口占用", 500)
				return
			}
		}
	} else if requested != previous {
		a.closeEntrance()
		if err := a.openEntrance(requested); err != nil {
			rollback := a.state.save()
			if rollback != nil || a.openEntrance(previous) != nil {
				http.Error(w, "切换失败，入口已停止，请检查端口占用和数据目录", 500)
				return
			}
			http.Error(w, "切换失败，已恢复原监听地址，请检查端口占用", 409)
			return
		}
	}
	a.state = s
	w.WriteHeader(http.StatusNoContent)
}

// Called from the host-side Compose command. No Docker socket or access
// to the host .env is needed inside the service.
func pendingBind() error {
	folder := os.Getenv("YISU_DATA")
	current := os.Getenv("YISU_PUBLISHED_BIND")
	if folder == "" || !validBind(current) {
		return errors.New("未检测到 Compose 监听配置")
	}
	b, err := os.ReadFile(filepath.Join(folder, "state.json"))
	if err != nil {
		return err
	}
	var state struct{ Listen string }
	if err = json.Unmarshal(b, &state); err != nil {
		return err
	}
	if validBind(state.Listen) && state.Listen != current {
		fmt.Println(state.Listen)
	}
	return nil
}
