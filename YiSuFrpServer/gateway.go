package main

import (
	"bufio"
	"bytes"
	"crypto/sha256"
	"crypto/subtle"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"io"
	"net"
	"slices"
	"sort"
	"strconv"
	"time"
)

// Old clients reject the entire directory on an unknown kind. Negotiate
// extended mappings only on the control connection, leaving FRP unchanged.
const mappingProtocol = "yisu-mappings/2"

// The gateway tracks each login and its data connections on one public port.
type session struct {
	ID, IP, Mapping string
	Parent          net.Conn
	Keys            map[string]Identity
	Port            int
	Start           time.Time
	Control         bool
	Expiry          *time.Timer
}
type gateway struct {
	app              *App
	server, upstream *tls.Config
	hello            []byte
}
type buffered struct {
	net.Conn
	reader *bufio.Reader
}

func (b buffered) Read(p []byte) (int, error) { return b.reader.Read(p) }

func newGateway(a *App) (*gateway, error) {
	s := a.state
	cert, err := tls.X509KeyPair([]byte(s.Server.Cert), []byte(s.Server.Key))
	if err != nil {
		return nil, err
	}
	provider, err := tls.X509KeyPair([]byte(s.Provider.Cert), []byte(s.Provider.Key))
	if err != nil {
		return nil, err
	}
	roots := x509.NewCertPool()
	block, _ := pem.Decode([]byte(s.Server.CA))
	if block == nil || !roots.AppendCertsFromPEM([]byte(s.Server.CA)) {
		return nil, fmt.Errorf("无效的服务端 CA")
	}
	hello, _ := json.Marshal(map[string]any{"name": s.Host, "ca": block.Bytes})
	return &gateway{app: a, hello: append(hello, '\n'),
		server:   &tls.Config{Certificates: []tls.Certificate{cert}, MinVersion: tls.VersionTLS13, SessionTicketsDisabled: true},
		upstream: &tls.Config{RootCAs: roots, ServerName: s.Host, Certificates: []tls.Certificate{provider}, MinVersion: tls.VersionTLS13}}, nil
}

func (g *gateway) serve(ln net.Listener) {
	a := g.app
	for {
		c, err := ln.Accept()
		if err != nil {
			return
		}
		a.mu.Lock()
		if ln != a.entry.active || len(a.entry.peers) >= 256 {
			a.mu.Unlock()
			c.Close()
			continue
		}
		a.entry.peers[c] = struct{}{}
		a.mu.Unlock()
		go func() {
			defer func() { c.Close(); a.mu.Lock(); delete(a.entry.peers, c); a.mu.Unlock() }()
			g.handle(c)
		}()
	}
}

func (g *gateway) handle(raw net.Conn) {
	raw.SetDeadline(time.Now().Add(8 * time.Second))
	r := bufio.NewReader(raw)
	first, err := r.Peek(1)
	if err != nil {
		return
	}
	if first[0] == 'Y' {
		var prefix [6]byte
		if _, err := io.ReadFull(r, prefix[:]); err != nil || (string(prefix[:]) != "YISU2\n" && string(prefix[:]) != "YISU3\n") {
			return
		}
		if _, err := raw.Write(g.hello); err != nil {
			return
		}
		cfg := g.server.Clone()
		cfg.NextProtos = []string{mappingProtocol}
		c := tls.Server(buffered{raw, r}, cfg)
		if c.Handshake() == nil {
			g.login(raw, c, prefix[4] == '3')
		}
		return
	}
	if first[0] != 0x16 {
		return
	}
	cfg := g.server.Clone()
	// TLS proves possession of the private key. Authorize the certificate against
	// the current account list under the same lock that registers the connection.
	cfg.ClientAuth = tls.RequireAnyClientCert
	c := tls.Server(buffered{raw, r}, cfg)
	if c.Handshake() != nil {
		return
	}
	leaf := c.ConnectionState().PeerCertificates[0]
	a := g.app
	internal := a.authorize(raw, leaf)
	if internal == 0 {
		return
	}
	defer a.remove(raw)
	addr := net.JoinHostPort("127.0.0.1", strconv.Itoa(internal))
	dst, err := tls.DialWithDialer(&net.Dialer{Timeout: 5 * time.Second}, "tcp", addr, g.upstream)
	if err != nil {
		return
	}
	defer dst.Close()
	raw.SetDeadline(time.Time{})
	done := make(chan struct{})
	go func() { io.Copy(dst, c); dst.Close(); close(done) }()
	io.Copy(c, dst)
	raw.Close()
	<-done
}

type ClientMapping struct {
	ID, Name, Kind, Status string
	TargetPort, LocalPort  int
	Profile                Profile
}
type Directory struct {
	Account, Device string
	Mappings        []ClientMapping
}

func (g *gateway) login(raw net.Conn, c *tls.Conn, multi bool) {
	var secret [32]byte
	if _, err := io.ReadFull(c, secret[:]); err != nil {
		return
	}
	a := g.app
	ok := a.signIn(raw, secret, multi)
	clear(secret[:])
	if !ok {
		io.WriteString(c, "null\n")
		return
	}
	defer a.remove(raw)
	extended := multi && c.ConnectionState().NegotiatedProtocol == mappingProtocol
	var previous []byte
	for {
		data, err := a.directory(raw, extended)
		if err != nil {
			return
		}
		payload := data
		if bytes.Equal(previous, data) {
			payload = []byte("null")
		}
		previous = data
		if _, err = c.Write(append(payload, '\n')); err != nil {
			return
		}
		for {
			raw.SetDeadline(time.Now().Add(20 * time.Second))
			var b [1]byte
			if _, err := io.ReadFull(c, b[:]); err != nil {
				return
			}
			if b[0] == 3 && multi {
				if _, err := io.ReadFull(c, b[:]); err != nil || b[0] == 0 || b[0] > 32 {
					return
				}
				id := make([]byte, int(b[0]))
				if _, err := io.ReadFull(c, id); err != nil {
					return
				}
				b[0] = 0
				if a.probe(raw, string(id)) {
					b[0] = 1
				}
				if _, err := c.Write(b[:]); err != nil {
					return
				}
				continue
			}
			if b[0] == 2 && multi {
				break
			}
			if b[0] != 1 {
				return
			}
			if _, err := c.Write(b[:]); err != nil {
				return
			}
		}
	}
}

// A probe accepts only an authorized mapping ID, never a client-provided address.
func (a *App) probe(raw net.Conn, id string) bool {
	a.mu.Lock()
	v, ok := a.sessions[raw]
	if !ok || v.Keys == nil || !a.state.allowed(v.ID, id) || v.Keys[id].Cert == "" {
		a.mu.Unlock()
		return false
	}
	m := *a.state.mapping(id)
	a.mu.Unlock()
	if m.Kind != "TCP" && m.Kind != "V2RAY" {
		return false
	}
	deadline := time.Now().Add(3 * time.Second)
	c, err := net.DialTimeout("tcp", net.JoinHostPort(m.Host, strconv.Itoa(m.TargetPort)), 3*time.Second)
	if err != nil {
		return false
	}
	defer c.Close()
	c.SetDeadline(deadline)
	return m.Kind != "V2RAY" || socksGreeting(c) == nil
}

func (a *App) track(raw net.Conn, d Device, v session) {
	addr := raw.RemoteAddr().(*net.TCPAddr)
	v.ID, v.IP, v.Port, v.Start = d.ID, addr.IP.String(), addr.Port, time.Now().UTC()
	v.Expiry = time.AfterFunc(time.Until(d.Expires), func() { raw.Close() })
	a.sessions[raw] = v
}

func (a *App) signIn(raw net.Conn, secret [32]byte, multi bool) bool {
	hash := sha256.Sum256(secret[:])
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.state.Paused {
		return false
	}
	for i, d := range a.state.Devices {
		if !time.Now().Before(d.Expires) || subtle.ConstantTimeCompare(hash[:], d.Digest) != 1 {
			continue
		}
		v := session{Control: true}
		if multi {
			v.Keys = make(map[string]Identity)
		} else {
			if !a.state.allowed(d.ID, legacyID) {
				return false
			}
			v.Mapping = legacyID
		}
		if len(d.SealedToken) == 0 {
			a.state.migrateToken(i, secret[:])
		}
		a.track(raw, d, v)
		return true
	}
	return false
}

func (a *App) directory(raw net.Conn, extended bool) ([]byte, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	v, ok := a.sessions[raw]
	if !ok || a.state.Paused {
		return nil, fmt.Errorf("closed")
	}
	for _, d := range a.state.Devices {
		if d.ID != v.ID || !time.Now().Before(d.Expires) {
			continue
		}
		dir := Directory{d.ID, d.Name, []ClientMapping{}}
		for _, m := range a.state.Mappings {
			if !extended && (m.Kind == "UDP" || m.Kind == "V2RAY") {
				continue
			}
			if !m.Enabled || !slices.Contains(d.Grants, m.ID) {
				continue
			}
			p := Profile{1, a.state.Host, a.port, d.Name, m.Token, m.Secret, a.state.Server.CA, d.Cert, d.Key}
			if v.Keys == nil {
				if m.ID == legacyID {
					return json.Marshal(p)
				}
				continue
			}
			// Ephemeral client certificates are scoped to this control session and route.
			key, exists := v.Keys[m.ID]
			if !exists {
				var err error
				key, err = issue(d.ID, "", time.Now())
				if err != nil {
					return nil, err
				}
				v.Keys[m.ID] = key
			}
			p.Cert, p.Key = key.Cert, key.Key
			dir.Mappings = append(dir.Mappings, ClientMapping{m.ID, m.Name, m.Kind, a.routeState(m), m.TargetPort, m.LocalPort, p})
		}
		if v.Keys != nil {
			return json.Marshal(dir)
		}
	}
	return nil, fmt.Errorf("account unavailable")
}

// TLS verifies key possession. Only the issuer of the selected mapping may
// authorize its data stream, and the account's current grant is checked again.
func (a *App) authorize(raw net.Conn, leaf *x509.Certificate) int {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.state.Paused {
		return 0
	}
	var id, device string
	var parent net.Conn
	for c, v := range a.sessions {
		for mid, key := range v.Keys {
			block, _ := pem.Decode([]byte(key.Cert))
			if block != nil && bytes.Equal(block.Bytes, leaf.Raw) {
				id, device, parent = mid, v.ID, c
				break
			}
		}
		if parent != nil {
			break
		}
	}
	if parent == nil {
		id = legacyID
		if m := a.state.mapping(id); m == nil || m.Kind == "UDP" || m.Kind == "V2RAY" {
			return 0
		}
	}
	t := a.routes[id]
	if t == nil || t.status.Load() != "ready" {
		return 0
	}
	for _, d := range a.state.Devices {
		if !time.Now().Before(d.Expires) || !a.state.allowed(d.ID, id) {
			continue
		}
		if parent != nil {
			if device != d.ID || time.Now().After(leaf.NotAfter) {
				continue
			}
		} else {
			roots := x509.NewCertPool()
			if !roots.AppendCertsFromPEM([]byte(d.CA)) {
				continue
			}
			if _, err := leaf.Verify(x509.VerifyOptions{Roots: roots, KeyUsages: []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth}}); err != nil {
				continue
			}
		}
		a.track(raw, d, session{Mapping: id, Parent: parent})
		return t.internal
	}
	return 0
}
func (a *App) remove(c net.Conn) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if v, ok := a.sessions[c]; ok {
		v.Expiry.Stop()
		if v.Keys != nil {
			for data, s := range a.sessions {
				if s.Parent == c {
					data.Close()
				}
			}
		}
		delete(a.sessions, c)
	}
}

// Called while holding the account lock. Close both the ping and the data sockets.
func (a *App) disconnect(id string) {
	for c, s := range a.sessions {
		if id == "" || id == s.ID {
			s.Expiry.Stop()
			c.Close()
			delete(a.sessions, c)
		}
	}
}
func (a *App) status() map[string]any {
	online := make([]map[string]any, 0)
	accounts := make([]map[string]any, 0, len(a.state.Devices))
	for _, d := range a.state.Devices {
		count := 0
		for conn, v := range a.sessions {
			if v.ID != d.ID || (v.Control && v.Keys == nil) || v.Parent != nil {
				continue
			}
			count++
			routes := []string{}
			for _, m := range a.state.Mappings {
				if v.Mapping == m.ID {
					routes = append(routes, m.Name)
					continue
				}
				for _, data := range a.sessions {
					if data.Parent == conn && data.Mapping == m.ID {
						routes = append(routes, m.Name)
						break
					}
				}
			}
			online = append(online, map[string]any{"mappings": routes, "name": d.Name, "ip": v.IP, "port": v.Port, "since": v.Start})
		}
		accounts = append(accounts, map[string]any{
			"grants": d.Grants, "id": d.ID, "name": d.Name, "issued": d.Issued, "expires": d.Expires,
			"online": count, "legacy": len(d.Digest) == 0, "tokenReady": len(d.SealedToken) != 0,
		})
	}
	sort.Slice(online, func(i, j int) bool { return online[i]["since"].(time.Time).Before(online[j]["since"].(time.Time)) })
	mappings, status := a.mappingStatus()
	target := ""
	if m := a.state.mapping(legacyID); m != nil {
		target = net.JoinHostPort(m.Host, strconv.Itoa(m.TargetPort))
	}
	return map[string]any{"listen": a.listenStatus(), "mappings": mappings, "version": version, "endpoint": net.JoinHostPort(a.state.Host, strconv.Itoa(a.port)), "target": target, "status": status, "paused": a.state.Paused, "accounts": accounts, "connections": online}
}
