use super::*;

// ---------------------------------------------------------------- 流

/// 握手完成后的连接。`Read`/`Write` 直接收发明文应用数据。
pub struct TlsStream {
    stream: TcpStream,
    read: RecordKey,
    write: RecordKey,
    read_seq: u64,
    write_seq: u64,
    /// 已解密但还没被 read() 取走的数据
    pending: Vec<u8>,
    /// 对端发过 close_notify（或被当成 EOF），之后 read() 一律返回 0
    eof: bool,
}

impl TlsStream {
    /// 连上并完成握手。`roots` 为空时现场加载系统根证书。
    pub fn connect(
        host: &str,
        addr: SocketAddr,
        timeout: Duration,
        roots: Option<&[Cert]>,
    ) -> Result<TlsStream> {
        let stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let _ = stream.set_nodelay(true);
        Self::handshake(stream, host, roots)
    }

    pub fn handshake(
        mut stream: TcpStream,
        host: &str,
        roots: Option<&[Cert]>,
    ) -> Result<TlsStream> {
        let (r, w, rseq, wseq) = Self::perform_handshake(&mut stream, host, roots)?;
        Ok(TlsStream {
            stream,
            read: r,
            write: w,
            read_seq: rseq,
            write_seq: wseq,
            pending: Vec::new(),
            eof: false,
        })
    }

    pub(crate) fn perform_handshake(
        stream: &mut TcpStream,
        host: &str,
        roots: Option<&[Cert]>,
    ) -> Result<(RecordKey, RecordKey, u64, u64)> {
        let roots_owned;
        let roots: &[Cert] = match roots {
            Some(r) => r,
            None => {
                roots_owned =
                    x509::system_roots().map_err(|_| TlsError::Cert("no system CA bundle"))?;
                &roots_owned
            }
        };

        // ---- ClientHello
        let secret = random_bytes(32);
        let sk = x25519_private(&secret);
        let pubkey = x25519::public_key(&sk);
        let random = random_bytes(32);
        let session_id = random_bytes(32);
        let hello = build_client_hello(host, &pubkey, &random, &session_id);
        let mut transcript = Vec::with_capacity(2048);
        transcript.extend_from_slice(&hello);
        write_plain(stream, CT_HANDSHAKE, &hello)?;

        // ---- ServerHello（明文）
        let mut sh_buf = Vec::new();
        loop {
            let (ct, _header, content) = read_record(stream)?;
            match ct {
                CT_CHANGE_CIPHER_SPEC => continue, // 兼容中间盒的空 CCS
                CT_HANDSHAKE => {
                    let mut r = Reader::new(&content);
                    let typ = r.next_u8()?;
                    if typ != HS_SERVER_HELLO {
                        return Err(TlsError::Protocol("expected ServerHello"));
                    }
                    let len = r.next_u24()?;
                    let body = r.take(len)?;
                    sh_buf.extend_from_slice(&[HS_SERVER_HELLO]);
                    sh_buf.extend_from_slice(&u24(len));
                    sh_buf.extend_from_slice(body);
                    transcript.extend_from_slice(&sh_buf);
                    break;
                }
                CT_ALERT => {
                    let mut r = Reader::new(&content);
                    return Err(TlsError::Alert(
                        r.next_u8().unwrap_or(0),
                        r.next_u8().unwrap_or(0),
                    ));
                }
                _ => return Err(TlsError::Protocol("unexpected record during handshake")),
            }
        }
        let sh = parse_server_hello(&sh_buf)?;

        // 服务端没回 supported_versions 就是只认 1.2：交给 tls12 那段跑完
        if let ServerHelloKind::V12 {
            suite,
            server_random,
            ems,
        } = sh.kind
        {
            let mut cr = [0u8; 32];
            cr.copy_from_slice(&random);
            let r = tls12::handshake(
                stream,
                host,
                roots,
                &hello,
                &sh_buf,
                &cr,
                &server_random,
                suite,
                ems,
            )
            .map_err(map12)?;
            return Ok((
                RecordKey::V12(r.read),
                RecordKey::V12(r.write),
                r.read_seq,
                r.write_seq,
            ));
        }
        let (suite, server_ks) = match sh.kind {
            ServerHelloKind::V13 { suite, key_share } => (suite, key_share),
            ServerHelloKind::V12 { .. } => unreachable!("1.2 在上面已经返回"),
        };
        // 我们每次都用新的 32 字节 legacy_session_id，服务端必须原样回显；
        // 回显了但长度不同就意味着对面理解成了 session resumption —— 不支持，直接拒
        if sh.session_id.as_deref().map(<[u8]>::len) != Some(32) {
            return Err(TlsError::Protocol("server did not echo session id"));
        }

        // ---- 密钥派生
        let shared = x25519::shared_secret(&sk, &server_ks);
        if std::env::var("RSBOOT_TLS_DEBUG").is_ok() {
            eprintln!("sk={}", hex(&sk));
            eprintln!("peer={}", hex(&server_ks));
        }
        // RFC 8446 §7.1：Early Secret 的 salt 与 IKM 都是"0"，在 HKDF 里指
        // 32 字节全零（不是空串——空 salt 的 HMAC 结果与 32 个零字节不同）
        let early = hkdf_extract(&[0u8; 32], &[0u8; 32]);
        // Derive-Secret 的 context 是「空 transcript 的哈希」= SHA256("")，
        // 不是空字节串。RFC 8448 §3 给出的 info 里那 32 字节 e3b0c442… 就是它，
        // 传错会让 handshake_secret 之后的值全部与标准实现分叉。
        let empty_hash = sha256::sha256(&[]);
        let derived = expand_label(&early, "derived", &empty_hash, 32);
        let handshake_secret = hkdf_extract(&derived, &shared);
        let th_sh = sha256::sha256(&transcript);
        let c_hs = expand_label(&handshake_secret, "c hs traffic", &th_sh, 32);
        let s_hs = expand_label(&handshake_secret, "s hs traffic", &th_sh, 32);
        if std::env::var("RSBOOT_TLS_DEBUG").is_ok() {
            eprintln!("suite={:?}", suite);
            eprintln!("hello={}", hex(&transcript[..hello.len()]));
            eprintln!("sh={}", hex(&sh_buf));
            eprintln!("shared={}", hex(&shared));
            eprintln!("early={}", hex(&early));
            eprintln!("derived={}", hex(&derived));
            eprintln!("hs={}", hex(&handshake_secret));
            eprintln!("th_sh={}", hex(&th_sh));
            eprintln!("c_hs={}", hex(&c_hs));
            eprintln!("s_hs={}", hex(&s_hs));
        }

        let read_hs = traffic_key(&s_hs, suite);
        if std::env::var("RSBOOT_TLS_DEBUG").is_ok() {
            eprintln!("rkey={}", hex(&read_hs.key));
            eprintln!("riv={}", hex(&read_hs.iv));
        }
        let read = RecordKey::V13(read_hs);
        let mut read_seq = 0u64;

        // ---- 加密握手：EE / Certificate / CertificateVerify / Finished
        let mut leaf: Option<Cert> = None;
        let mut inters: Vec<Cert> = Vec::new();
        let mut finished_verified = false;
        let mut hs_buf = Vec::new(); // 待解析的握手字节流
        let server_finished_key = expand_label(&s_hs, "finished", &[], 32);

        while !finished_verified {
            // 先从缓冲里取完整握手消息
            loop {
                if hs_buf.len() < 4 {
                    break;
                }
                let typ = hs_buf[0];
                let len = u32::from_be_bytes([0, hs_buf[1], hs_buf[2], hs_buf[3]]) as usize;
                if std::env::var("RSBOOT_TLS_DEBUG").is_ok() {
                    eprintln!("  hs msg typ={typ} len={len} buf={}", hs_buf.len());
                }
                if hs_buf.len() < 4 + len {
                    break;
                }
                let msg: Vec<u8> = hs_buf.drain(..4 + len).collect();
                match typ {
                    HS_ENCRYPTED_EXTENSIONS => {
                        transcript.extend_from_slice(&msg);
                    }
                    HS_CERTIFICATE => {
                        transcript.extend_from_slice(&msg);
                        let certs = parse_certificate(&msg[4..])?;
                        if certs.is_empty() {
                            return Err(TlsError::Cert("empty certificate list"));
                        }
                        let mut parsed = Vec::with_capacity(certs.len());
                        for c in &certs {
                            parsed.push(x509::parse(c).map_err(|e| TlsError::Cert(e.0))?);
                        }
                        leaf = parsed.first().cloned();
                        inters = parsed.into_iter().skip(1).collect();
                    }
                    HS_CERTIFICATE_VERIFY => {
                        // 签名覆盖"到 Certificate 为止"的 transcript
                        let pre = sha256::sha256(&transcript);
                        transcript.extend_from_slice(&msg);
                        let body = &msg[4..];
                        verify_certificate_verify(body, leaf.as_ref(), &inters, roots, host, &pre)?;
                    }
                    HS_FINISHED => {
                        // Finished 的 MAC 覆盖的是"Finished 之前"的转录，
                        // 所以先算再把它自己（以及后续的 NewSessionTicket）追加进去
                        let th = sha256::sha256(&transcript);
                        let want = hmac_sha256(&server_finished_key, &th);
                        if body_of(&msg) != want {
                            return Err(TlsError::Protocol("server Finished mismatch"));
                        }
                        transcript.extend_from_slice(&msg);
                        finished_verified = true;
                    }
                    HS_NEW_SESSION_TICKET => {
                        transcript.extend_from_slice(&msg);
                    }
                    _ => {
                        transcript.extend_from_slice(&msg);
                    }
                }
                if finished_verified {
                    break;
                }
            }
            if finished_verified {
                break;
            }
            // 缓冲区不够，再读一条记录
            let (ct, content) = read_encrypted(stream, &read, read_seq)?;
            if ct != CT_CHANGE_CIPHER_SPEC {
                read_seq += 1;
            }
            if ct == CT_ALERT {
                let mut r = Reader::new(&content);
                return Err(TlsError::Alert(
                    r.next_u8().unwrap_or(0),
                    r.next_u8().unwrap_or(0),
                ));
            }
            hs_buf.extend_from_slice(&content);
        }

        // ---- master secret 与应用密钥
        let derived2 = expand_label(&handshake_secret, "derived", &empty_hash, 32);
        let master = hkdf_extract(&derived2, &[0u8; 32]);
        let th_full = sha256::sha256(&transcript);
        let c_ap = expand_label(&master, "c ap traffic", &th_full, 32);
        let s_ap = expand_label(&master, "s ap traffic", &th_full, 32);

        // ---- 客户端 Finished
        let client_finished_key = expand_label(&c_hs, "finished", &[], 32);
        let th_cf = sha256::sha256(&transcript);
        let fin = hmac_sha256(&client_finished_key, &th_cf);
        let mut msg = vec![HS_FINISHED, 0, 0, 32];
        msg.extend_from_slice(&fin);
        transcript.extend_from_slice(&msg);
        let write = RecordKey::V13(traffic_key(&c_hs, suite));
        let seq_for_write = 0u64;
        write_encrypted(stream, &write, seq_for_write, CT_HANDSHAKE, &msg)?;

        // ---- 切换为应用数据密钥
        let read_key = traffic_key(&s_ap, suite);
        let write_key = traffic_key(&c_ap, suite);
        let _ = (server_finished_key, read_seq as u8);
        // 客户端 handshake 记录用掉 seq 0，应用数据从 0 重新计数
        Ok((RecordKey::V13(read_key), RecordKey::V13(write_key), 0, 0))
    }

    pub(crate) fn read_record_encrypted(&mut self) -> Result<Vec<u8>> {
        let (ct, content) = read_encrypted(&mut self.stream, &self.read, self.read_seq)?;
        self.read_seq += 1;
        match ct {
            CT_APPLICATION_DATA => Ok(content),
            CT_ALERT => {
                let mut r = Reader::new(&content);
                let level = r.next_u8().unwrap_or(2);
                let desc = r.next_u8().unwrap_or(0);
                // close_notify(0) 是正常收尾：当成 EOF，别让上层看见一个错误
                if desc == 0 && level == 1 {
                    self.eof = true;
                    return Ok(Vec::new());
                }
                Err(TlsError::Alert(level, desc))
            }
            // 握手消息（NewSessionTicket 等）在应用阶段直接忽略
            _ => Ok(Vec::new()),
        }
    }
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.eof {
            return Ok(0);
        }
        if self.pending.is_empty() {
            loop {
                match self.read_record_encrypted() {
                    Ok(v) => {
                        if !v.is_empty() {
                            self.pending = v;
                            break;
                        }
                    }
                    Err(TlsError::Io(e)) => return Err(e),
                    Err(e) => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            e.to_string(),
                        ))
                    }
                }
            }
        }
        let n = buf.len().min(self.pending.len());
        buf[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // 单条记录上限 2^14，超了就切
        let mut off = 0;
        while off < buf.len() {
            let n = (buf.len() - off).min(16384);
            let seq = self.write_seq;
            let res = write_encrypted(
                &mut self.stream,
                &self.write,
                seq,
                CT_APPLICATION_DATA,
                &buf[off..off + n],
            );
            match res {
                Ok(()) => {
                    self.write_seq += 1;
                    off += n;
                }
                Err(TlsError::Io(e)) => return Err(e),
                Err(e) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        e.to_string(),
                    ))
                }
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}
