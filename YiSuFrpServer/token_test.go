package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
)

func testServer(t *testing.T) *App {
	t.Helper()
	t.Chdir(t.TempDir())
	s, err := loadState(loopback)
	if err != nil {
		t.Fatal(err)
	}
	s.Mappings = []Mapping{}
	return &App{state: s, password: random(16), sessions: make(map[net.Conn]session)}
}

func callAdmin(t *testing.T, a *App, path string, data any, want int) string {
	t.Helper()
	body, err := json.Marshal(data)
	if err != nil {
		t.Fatal(err)
	}
	method := http.MethodPost
	if data == nil {
		method = http.MethodGet
	}
	r := httptest.NewRequest(method, "http://localhost/admin/api/"+path, bytes.NewReader(body))
	r.AddCookie(&http.Cookie{Name: cookieName, Value: a.admin.replace("", true)})
	r.Header.Set("X-YiSu", "1")
	w := httptest.NewRecorder()
	a.handle(w, r)
	if w.Code != want || w.Header().Get("Cache-Control") != "no-store" {
		t.Fatalf("%s: got HTTP %d, expected %d and no-store", path, w.Code, want)
	}
	if w.Code != 200 || path == "status" {
		if strings.Contains(w.Body.String(), "ys2_") || strings.Contains(w.Body.String(), "SealedToken") {
			t.Fatal("unexpected token disclosure")
		}
		return w.Body.String()
	}
	var out struct{ Token string }
	if json.Unmarshal(w.Body.Bytes(), &out) != nil || !strings.HasPrefix(out.Token, "ys2_") {
		t.Fatal("expected a token")
	}
	return out.Token
}

func TestTokenLifecycle(t *testing.T) {
	a := testServer(t)
	issued := callAdmin(t, a, "create", map[string]string{"name": "test"}, 200)
	d := a.state.Devices[0]
	req := map[string]string{"id": d.ID, "password": a.password}
	before, err := os.ReadFile("state.json")
	if err != nil || len(d.SealedToken) == 0 || bytes.Contains(before, []byte(issued)) {
		t.Fatal("missing ciphertext or plaintext token in state")
	}
	encoded := base64.StdEncoding.EncodeToString(d.SealedToken)
	if strings.Contains(callAdmin(t, a, "status", nil, 200), encoded) {
		t.Fatal("ciphertext in status")
	}
	callAdmin(t, a, "token", map[string]string{"id": d.ID, "password": "wrong"}, 403)
	callAdmin(t, a, "token", map[string]string{"id": d.ID}, 403)
	a.state, err = loadState(loopback)
	if err != nil {
		t.Fatal(err)
	}
	if callAdmin(t, a, "token", req, 200) != issued {
		t.Fatal("token changed across restart")
	}
	after, err := os.ReadFile("state.json")
	if err != nil || !bytes.Equal(before, after) {
		t.Fatal("view modified state")
	}
	reset := callAdmin(t, a, "reset", map[string]string{"id": d.ID}, 200)
	if reset == issued || callAdmin(t, a, "token", req, 200) != reset {
		t.Fatal("reset did not replace the token")
	}
	a.state.Devices[0].SealedToken = d.SealedToken
	callAdmin(t, a, "token", req, 500)
	callAdmin(t, a, "delete", map[string]string{"id": d.ID}, 204)
	callAdmin(t, a, "token", req, 404)
}

func TestTokenRequiresSameOriginAdminPost(t *testing.T) {
	a := testServer(t)
	for _, test := range []struct {
		method, origin  string
		session, header bool
		want            int
	}{
		{"POST", "", false, true, 401},
		{"POST", "http://example.org", true, true, 403},
		{"POST", "", true, false, 403},
		{"GET", "", true, true, 403},
	} {
		r := httptest.NewRequest(test.method, "http://localhost/admin/api/token", nil)
		r.Header.Set("Origin", test.origin)
		if test.header {
			r.Header.Set("X-YiSu", "1")
		}
		if test.session {
			r.AddCookie(&http.Cookie{Name: cookieName, Value: a.admin.replace("", true)})
		}
		w := httptest.NewRecorder()
		a.handle(w, r)
		if w.Code != test.want {
			t.Fatalf("got %d, want %d", w.Code, test.want)
		}
	}
}

type testClient struct{ net.Conn }

func (*testClient) RemoteAddr() net.Addr {
	return &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1), Port: 12345}
}
func (*testClient) Close() error { return nil }

func TestDigestOnlyUpgrade(t *testing.T) {
	a := testServer(t)
	token := callAdmin(t, a, "create", map[string]string{"name": "older"}, 200)
	raw, err := base64.RawURLEncoding.DecodeString(strings.TrimPrefix(token, "ys2_"))
	if err != nil || len(raw) != 64 {
		t.Fatal("unexpected token format")
	}
	secret := [32]byte(raw[32:])
	a.state.Devices[0].SealedToken = nil
	if err := a.state.save(); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(tokenKeyFile); err != nil {
		t.Fatal(err)
	}
	req := map[string]string{"id": a.state.Devices[0].ID, "password": a.password}
	callAdmin(t, a, "token", req, 409)
	conn := &testClient{}
	defer a.remove(conn)
	if a.signIn(conn, [32]byte{}, true) || len(a.state.Devices[0].SealedToken) != 0 {
		t.Fatal("failed authentication migrated a token")
	}
	if !a.signIn(conn, secret, true) {
		t.Fatal("legacy login failed")
	}
	a.state, err = loadState(loopback)
	if err != nil {
		t.Fatal(err)
	}
	if callAdmin(t, a, "token", req, 200) != token || len(a.sessions) != 1 {
		t.Fatal("upgrading changed token or connection")
	}
	if err := os.Remove(tokenKeyFile); err != nil {
		t.Fatal(err)
	}
	callAdmin(t, a, "token", req, 500)
	callAdmin(t, a, "reset", req, 500)
	a.remove(conn)
	if !a.signIn(conn, secret, true) {
		t.Fatal("missing key broke login")
	}
	if _, err := os.Stat(tokenKeyFile); !os.IsNotExist(err) {
		t.Fatal("lost key was silently replaced")
	}
}
