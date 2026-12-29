package main

import (
	"context"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"time"
)

type Tunnel struct {
	bin, target, dir, proxy, kind string
	targetPort, internal          int
	status                        atomic.Value
	cancel                        context.CancelFunc
	done                          chan struct{}
}

func (t *Tunnel) stop() {
	if t.cancel != nil {
		t.cancel()
		<-t.done
		t.cancel = nil
	}
	t.status.Store("paused")
}

func (t *Tunnel) configure(s State, host string, port int) error {
	if err := os.MkdirAll(t.dir, 0700); err != nil {
		return err
	}
	trust := s.Provider.CA
	server := fmt.Sprintf(`bindAddr = %q
bindPort = %d
proxyBindAddr = "127.0.0.1"
auth.token = %q
transport.tls.force = true
transport.tls.certFile = "server.crt"
transport.tls.keyFile = "server.key"
transport.tls.trustedCaFile = "clients.crt"
`, "127.0.0.1", t.internal, s.Token)
	home := fmt.Sprintf(`serverAddr = "127.0.0.1"
serverPort = %d
loginFailExit = false
auth.token = %q
transport.tls.enable = true
transport.tls.serverName = %q
transport.tls.trustedCaFile = "server-ca.crt"
transport.tls.certFile = "provider.crt"
transport.tls.keyFile = "provider.key"
[[proxies]]
name = %q
type = "stcp"
localIP = %q
localPort = %d
secretKey = %q
`, t.internal, s.Token, s.Host, t.proxy, host, port, s.Secret)
	for path, data := range map[string]string{
		"frps.toml": server, "home.toml": home, "server.crt": s.Server.Cert, "server.key": s.Server.Key,
		"clients.crt": trust, "server-ca.crt": s.Server.CA, "provider.crt": s.Provider.Cert, "provider.key": s.Provider.Key,
	} {
		if err := os.WriteFile(filepath.Join(t.dir, path), []byte(data), 0600); err != nil {
			return err
		}
	}
	return nil
}

func (t *Tunnel) apply(s State) error {
	t.stop()
	if s.Paused {
		return nil
	}
	ctx, cancel := context.WithCancel(context.Background())
	host, port := t.target, t.targetPort
	if t.kind == "UDP" || t.kind == "V2RAY" {
		ln, err := net.Listen("tcp4", "127.0.0.1:0")
		if err != nil {
			cancel()
			t.status.Store("error")
			return err
		}
		host, port = "127.0.0.1", ln.Addr().(*net.TCPAddr).Port
		go t.serveRelay(ctx, ln)
	}
	if err := t.configure(s, host, port); err != nil {
		cancel()
		t.status.Store("error")
		return err
	}
	t.cancel = cancel
	t.done = make(chan struct{})
	t.status.Store("starting")
	go func() {
		defer close(t.done)
		for ctx.Err() == nil {
			t.status.Store("starting")
			t.run(ctx)
			t.status.Store("error")
			select {
			case <-ctx.Done():
				return
			case <-time.After(4 * time.Second):
			}
		}
	}()
	return nil
}

// Only expose known states to the dashboard, never forward raw logs or credentials.
type events struct {
	t       *Tunnel
	partial string
	ready   chan struct{}
}

func (w *events) Write(b []byte) (int, error) {
	parts := strings.Split(w.partial+string(b), "\n")
	for _, line := range parts[:len(parts)-1] {
		if w.ready != nil {
			if strings.Contains(line, "frps started successfully") {
				select {
				case w.ready <- struct{}{}:
				default:
				}
			}
			continue
		}
		switch {
		case strings.Contains(line, "["+w.t.proxy+"] start proxy success"):
			w.t.status.Store("ready")
		case strings.Contains(line, "try to connect to server"):
			w.t.status.Store("starting")
		case strings.Contains(line, "connect to server error"), strings.Contains(line, "start error"):
			w.t.status.Store("error")
		}
	}
	w.partial = parts[len(parts)-1]
	if len(w.partial) > 8192 {
		w.partial = ""
	}
	return len(b), nil
}

func (t *Tunnel) run(parent context.Context) {
	ctx, cancel := context.WithCancel(parent)
	defer cancel()
	exits := make(chan struct{}, 2)
	start := func(bin, cfg string, out io.Writer) bool {
		cmd := exec.CommandContext(ctx, filepath.Join(t.bin, bin), "-c", cfg)
		cmd.Dir = t.dir
		cmd.Stdout = out
		cmd.Stderr = out
		if err := cmd.Start(); err != nil {
			return false
		}
		go func() { _ = cmd.Wait(); exits <- struct{}{} }()
		return true
	}
	ready := make(chan struct{}, 1)
	if !start("frps", "frps.toml", &events{ready: ready}) {
		return
	}
	select {
	case <-ready:
	case <-exits:
		return
	case <-ctx.Done():
		<-exits
		return
	case <-time.After(10 * time.Second):
		cancel()
		<-exits
		return
	}
	if !start("frpc", "home.toml", &events{t: t}) {
		cancel()
		<-exits
		return
	}
	<-exits
	cancel()
	<-exits
}
