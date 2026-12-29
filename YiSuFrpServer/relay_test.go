package main

import (
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"io"
	"net"
	"testing"
	"time"
)

func TestDatagramMappingDirectory(t *testing.T) {
	a := testServer(t)
	var ids []string
	for i, kind := range []string{"HTTP", "TCP", "UDP", "V2RAY", "V2RAY"} {
		m := mappingInput{Name: kind + string(rune('a'+i)), Kind: kind, Host: loopback, TargetPort: 10808, LocalPort: 20001 + i, Enabled: true}
		if err := a.state.changeMapping(m, false, 7000); err != nil {
			t.Fatal(err)
		}
		ids = append(ids, a.state.Mappings[i].ID)
	}
	if !a.state.validMappings() || validKind("OTHER") {
		t.Fatal("mapping validation")
	}
	callAdmin(t, a, "create", map[string]any{"name": "check", "grants": ids[:4]}, 200)
	if _, err := loadState(loopback); err != nil {
		t.Fatal(err)
	}
	for _, extended := range []bool{false, true} {
		conn := &testClient{}
		a.track(conn, a.state.Devices[0], session{Control: true, Keys: make(map[string]Identity)})
		data, err := a.directory(conn, extended)
		if err != nil {
			t.Fatal(err)
		}
		var dir Directory
		if err = json.Unmarshal(data, &dir); err != nil {
			t.Fatal(err)
		}
		want := 2
		if extended {
			want = 4
		}
		if len(dir.Mappings) != want || len(a.sessions[conn].Keys) != want {
			t.Fatal("wrong visible mappings or credentials")
		}
		for i, m := range dir.Mappings {
			if m.ID != ids[i] || m.Kind != a.state.Mappings[i].Kind {
				t.Fatal("unexpected mapping")
			}
		}
		a.remove(conn)
	}
}

func TestUDPFrames(t *testing.T) {
	echo, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		t.Fatal(err)
	}
	defer echo.Close()
	go func() {
		buf := make([]byte, 65535)
		for {
			n, peer, err := echo.ReadFromUDP(buf)
			if err != nil {
				return
			}
			if _, err = echo.WriteToUDP(buf[:n], peer); err != nil {
				return
			}
		}
	}()
	local, remote := net.Pipe()
	defer local.Close()
	local.SetDeadline(time.Now().Add(5 * time.Second))
	tunnel := Tunnel{kind: "UDP", target: loopback, targetPort: echo.LocalAddr().(*net.UDPAddr).Port}
	go func() { defer remote.Close(); tunnel.relay(context.Background(), remote) }()
	for _, size := range []int{0, 1, 4096, 22000} {
		frame := bytes.Repeat([]byte{0x83}, size+2)
		binary.BigEndian.PutUint16(frame, uint16(size))
		for _, chunk := range [][]byte{frame[:1], frame[1:]} {
			if _, err := local.Write(chunk); err != nil {
				t.Fatal(err)
			}
		}
		got := make([]byte, len(frame))
		if _, err := io.ReadFull(local, got); err != nil || !bytes.Equal(frame, got) {
			t.Fatalf("size %d: %v", size, err)
		}
	}
}

func TestSocksUDPRelayAddress(t *testing.T) {
	client, server := net.Pipe()
	defer client.Close()
	client.SetDeadline(time.Now().Add(3 * time.Second))
	go func() {
		defer server.Close()
		var greeting [3]byte
		if _, err := io.ReadFull(server, greeting[:]); err != nil || greeting != [3]byte{5, 1, 0} {
			return
		}
		server.Write([]byte{5, 0})
		var req [10]byte
		if _, err := io.ReadFull(server, req[:]); err != nil || req[1] != 3 {
			return
		}
		server.Write([]byte{5, 0, 0, 1, 192, 0, 2, 99, 0x12, 0x34})
	}()
	if err := socksGreeting(client); err != nil {
		t.Fatal(err)
	}
	addr, err := associate(&testClient{client})
	if err != nil || addr != "127.0.0.1:4660" {
		t.Fatalf("bad UDP relay %q %v", addr, err)
	}
}
