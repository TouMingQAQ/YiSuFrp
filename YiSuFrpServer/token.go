package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/pem"
	"errors"
	"log"
	"os"
	"time"
)

const tokenKeyFile = "token-view.key"

// Called under App.mu in the server data directory. Never silently replace a
// missing key if the state still contains tokens encrypted with it.
func (s State) tokenCipher(create bool) (cipher.AEAD, error) {
	key, err := os.ReadFile(tokenKeyFile)
	if create && os.IsNotExist(err) {
		for _, d := range s.Devices {
			if len(d.SealedToken) != 0 {
				return nil, err
			}
		}
		key = make([]byte, 32)
		rand.Read(key)
		f, err := os.OpenFile(tokenKeyFile, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
		if err != nil {
			return nil, err
		}
		_, writeErr := f.Write(key)
		closeErr := f.Close()
		if err := errors.Join(writeErr, closeErr); err != nil {
			os.Remove(tokenKeyFile)
			return nil, err
		}
	} else if err != nil {
		return nil, err
	}
	if len(key) != 32 {
		return nil, errors.New("invalid token key")
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	return cipher.NewGCMWithRandomNonce(block)
}

func (s State) formatToken(secret []byte) (string, error) {
	block, _ := pem.Decode([]byte(s.Server.CA))
	if block == nil {
		return "", errors.New("invalid issuer")
	}
	pin := sha256.Sum256(block.Bytes)
	return "ys2_" + base64.RawURLEncoding.EncodeToString(append(pin[:], secret...)), nil
}

func (s State) sealToken(d *Device, secret []byte) error {
	box, err := s.tokenCipher(true)
	if err != nil {
		return err
	}
	d.SealedToken = box.Seal(nil, nil, secret, []byte(d.ID))
	return nil
}

func (s State) currentToken(d Device) (string, error) {
	box, err := s.tokenCipher(false)
	if err != nil {
		return "", err
	}
	secret, err := box.Open(nil, nil, d.SealedToken, []byte(d.ID))
	if err != nil {
		return "", err
	}
	defer clear(secret)
	digest := sha256.Sum256(secret)
	if len(secret) != 32 || subtle.ConstantTimeCompare(digest[:], d.Digest) != 1 {
		return "", errors.New("token does not match current credentials")
	}
	return s.formatToken(secret)
}

// Older versions stored only a digest. Upgrade once, after successful
// authentication. A storage failure must not deny an otherwise valid login.
func (s *State) migrateToken(index int, secret []byte) {
	d := &s.Devices[index]
	if s.sealToken(d, secret) != nil || s.save() != nil {
		d.SealedToken = nil
		log.Print("未能保存旧账号的加密令牌，请检查数据目录权限和 token-view.key")
	}
}

func (s State) issueToken(d *Device) (string, error) {
	now := time.Now().UTC()
	keys, err := issue(d.ID, "", now)
	if err != nil {
		return "", err
	}
	var secret [32]byte
	rand.Read(secret[:])
	defer clear(secret[:])
	if err := s.sealToken(d, secret[:]); err != nil {
		return "", err
	}
	digest := sha256.Sum256(secret[:])
	d.Digest = digest[:]
	d.Cert = keys.Cert
	d.Key = keys.Key
	d.CA = keys.CA
	d.Issued = now
	d.Expires = now.AddDate(1, 0, 0)
	return s.formatToken(secret[:])
}
