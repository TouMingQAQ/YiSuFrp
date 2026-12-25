package main

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/hex"
	"encoding/json"
	"encoding/pem"
	"errors"
	"math/big"
	"net"
	"os"
	"time"
)

type Identity struct{ CA, Cert, Key string }
type Device struct {
	Grants          []string
	ID, Name, CA    string
	Digest          []byte
	SealedToken     []byte `json:",omitempty"`
	Cert, Key       string
	Issued, Expires time.Time
}
type State struct {
	Listen              string `json:",omitempty"`
	Mappings            []Mapping
	Host, Token, Secret string
	Server, Provider    Identity
	Devices             []Device
	Paused              bool
}
type Profile struct {
	Version                            int
	Host                               string
	Port                               int
	Device                             string
	Token, Secret, ServerCA, Cert, Key string
}

func random(n int) string {
	b := make([]byte, n)
	rand.Read(b)
	return hex.EncodeToString(b)
}

// Each identity has an independent issuer. Its signing key never goes to disk.
// The public gateway checks the current issuer for every new client connection.
func issue(name, host string, now time.Time) (Identity, error) {
	var id Identity
	caKey, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return id, err
	}
	ca := &x509.Certificate{SerialNumber: big.NewInt(1), Subject: pkix.Name{CommonName: "YiSuFrp " + random(8)}, NotBefore: now.Add(-5 * time.Minute), NotAfter: now.AddDate(5, 0, 0), BasicConstraintsValid: true, IsCA: true, MaxPathLenZero: true, KeyUsage: x509.KeyUsageCertSign}
	root, err := x509.CreateCertificate(rand.Reader, ca, ca, &caKey.PublicKey, caKey)
	if err != nil {
		return id, err
	}
	k, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return id, err
	}
	leaf := &x509.Certificate{SerialNumber: big.NewInt(2), Subject: pkix.Name{CommonName: name}, NotBefore: ca.NotBefore, NotAfter: ca.NotAfter, KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth}}
	if host != "" {
		leaf.ExtKeyUsage = []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth}
		if ip := net.ParseIP(host); ip != nil {
			leaf.IPAddresses = []net.IP{ip}
		} else {
			leaf.DNSNames = []string{host}
		}
	} else if name != "provider" {
		leaf.NotAfter = now.AddDate(1, 0, 0)
	}
	der, err := x509.CreateCertificate(rand.Reader, leaf, ca, &k.PublicKey, caKey)
	if err != nil {
		return id, err
	}
	key, err := x509.MarshalPKCS8PrivateKey(k)
	if err != nil {
		return id, err
	}
	encode := func(kind string, b []byte) string {
		return string(pem.EncodeToMemory(&pem.Block{Type: kind, Bytes: b}))
	}
	return Identity{encode("CERTIFICATE", root), encode("CERTIFICATE", der), encode("PRIVATE KEY", key)}, nil
}

func loadState(host string) (State, error) {
	var s State
	b, err := os.ReadFile("state.json")
	if err == nil {
		if json.Unmarshal(b, &s) != nil || len(s.Secret) != 64 || len(s.Token) != 64 || s.Server.CA == "" || s.Provider.CA == "" || !s.validMappings() {
			return s, errors.New("状态文件损坏，请检查备份")
		}
		if s.Host != host {
			return s, errors.New("入口域名与已有数据不符，请恢复原域名或为新入口使用独立数据目录")
		}
		return s, nil
	}
	if !os.IsNotExist(err) {
		return s, err
	}
	s.Host = host
	s.Token = random(32)
	s.Secret = random(32)
	s.Server, err = issue("server", host, time.Now())
	if err != nil {
		return s, err
	}
	s.Provider, err = issue("provider", "", time.Now())
	if err != nil {
		return s, err
	}
	return s, s.save()
}
func (s State) save() error {
	b, err := json.Marshal(s)
	if err != nil {
		return err
	}
	if err = os.WriteFile("state.tmp", b, 0600); err != nil {
		return err
	}
	return os.Rename("state.tmp", "state.json")
}
