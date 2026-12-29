package main

import (
	"context"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"strconv"
	"time"
)

// Each STCP stream represents one UDP source or one SOCKS5 connection.
// Only the administrator's target may be dialed. The local adapter lives
// exactly as long as its mapping, including when the target is edited.
func (t *Tunnel) serveRelay(ctx context.Context, ln net.Listener) {
	defer ln.Close()
	stop := context.AfterFunc(ctx, func() { ln.Close() })
	defer stop()
	slots := make(chan struct{}, 512)
	for {
		stream, err := ln.Accept()
		if err != nil {
			return
		}
		select {
		case slots <- struct{}{}:
			go func() {
				defer func() { <-slots }()
				defer stream.Close()
				stop := context.AfterFunc(ctx, func() { stream.Close() })
				defer stop()
				t.relay(ctx, stream)
			}()
		default:
			stream.Close()
		}
	}
}

func socksGreeting(c net.Conn) error {
	if _, err := c.Write([]byte{5, 1, 0}); err != nil {
		return err
	}
	var reply [2]byte
	if _, err := io.ReadFull(c, reply[:]); err != nil {
		return err
	}
	if reply != [2]byte{5, 0} {
		return errors.New("需要免密 SOCKS5 服务")
	}
	return nil
}

// The SOCKS server can assign a different UDP port per association. Its
// address is often loopback or unspecified behind Docker, so use the verified
// TCP peer IP and only take the port from BND.ADDR/BND.PORT.
func associate(c net.Conn) (string, error) {
	if _, err := c.Write([]byte{5, 3, 0, 1, 0, 0, 0, 0, 0, 0}); err != nil {
		return "", err
	}
	var h [4]byte
	if _, err := io.ReadFull(c, h[:]); err != nil {
		return "", err
	}
	if h[0] != 5 || h[1] != 0 || h[2] != 0 {
		return "", errors.New("SOCKS5 UDP 请求失败")
	}
	var n int64
	switch h[3] {
	case 1:
		n = 4
	case 4:
		n = 16
	case 3:
		if _, err := io.ReadFull(c, h[:1]); err != nil {
			return "", err
		}
		n = int64(h[0])
	default:
		return "", errors.New("无效的 SOCKS5 地址")
	}
	if _, err := io.CopyN(io.Discard, c, n); err != nil {
		return "", err
	}
	if _, err := io.ReadFull(c, h[:2]); err != nil {
		return "", err
	}
	port := binary.BigEndian.Uint16(h[:2])
	if port == 0 {
		return "", errors.New("无效的 UDP 端口")
	}
	return net.JoinHostPort(c.RemoteAddr().(*net.TCPAddr).IP.String(), strconv.Itoa(int(port))), nil
}

func (t *Tunnel) relay(ctx context.Context, stream net.Conn) {
	dialer := net.Dialer{Timeout: 5 * time.Second}
	target := net.JoinHostPort(t.target, strconv.Itoa(t.targetPort))
	if t.kind == "V2RAY" {
		stream.SetDeadline(time.Now().Add(15 * time.Second))
		// The visitor has already negotiated no-auth with the local client.
		// 1 switches to an upstream SOCKS CONNECT stream, 3 to framed UDP.
		var cmd [1]byte
		if _, err := io.ReadFull(stream, cmd[:]); err != nil || (cmd[0] != 1 && cmd[0] != 3) {
			return
		}
		control, err := dialer.DialContext(ctx, "tcp", target)
		if err != nil {
			return
		}
		defer control.Close()
		control.SetDeadline(time.Now().Add(5 * time.Second))
		if socksGreeting(control) != nil {
			return
		}
		if cmd[0] == 1 {
			control.SetDeadline(time.Time{})
			stream.SetDeadline(time.Time{})
			go func() { io.Copy(control, stream); control.Close() }()
			io.Copy(stream, control)
			return
		}
		target, err = associate(control)
		if err != nil {
			return
		}
		control.SetDeadline(time.Time{})
		go func() { io.Copy(io.Discard, control); stream.Close() }()
	}
	udp, err := dialer.DialContext(ctx, "udp", target)
	if err != nil {
		return
	}
	defer udp.Close()
	if t.kind == "V2RAY" {
		if _, err = stream.Write([]byte{0}); err != nil {
			return
		}
	}
	stream.SetDeadline(time.Time{})
	relayDatagrams(stream, udp)
}

// Big-endian 16-bit lengths preserve packet boundaries, including empty
// datagrams. A connected UDP socket isolates responses by peer and target.
func relayDatagrams(stream, udp net.Conn) {
	go func() {
		defer stream.Close()
		buf := make([]byte, 65537)
		for {
			n, err := udp.Read(buf[2:])
			if err != nil {
				return
			}
			binary.BigEndian.PutUint16(buf[:2], uint16(n))
			stream.SetWriteDeadline(time.Now().Add(15 * time.Second))
			if _, err = stream.Write(buf[:n+2]); err != nil {
				return
			}
		}
	}()
	buf := make([]byte, 65535)
	for {
		stream.SetReadDeadline(time.Now().Add(2 * time.Minute))
		if _, err := io.ReadFull(stream, buf[:2]); err != nil {
			return
		}
		n := binary.BigEndian.Uint16(buf[:2])
		if _, err := io.ReadFull(stream, buf[:n]); err != nil {
			return
		}
		if _, err := udp.Write(buf[:n]); err != nil {
			return
		}
	}
}
