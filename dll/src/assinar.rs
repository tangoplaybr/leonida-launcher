//! Assinatura Ed25519 (RFC 8032), só a parte de assinar, sem bibliotecas: o SHA-512
//! e a curva em aritmética simples. Serve para a DLL provar ao nosso servidor que a
//! lista de peças vem do jogador dono da chave do FasterMP (a mesma que o servidor
//! já conhece). Nada aqui precisa ser rápido: é uma assinatura por compra.

// ------------------------------------------------------------------ SHA-512

const K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

pub fn sha512(dados: &[u8]) -> [u8; 64] {
    let mut h: [u64; 8] = [
        0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
        0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
    ];
    let mut msg = dados.to_vec();
    let bits = (dados.len() as u128) * 8;
    msg.push(0x80);
    while msg.len() % 128 != 112 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for bloco in msg.chunks(128) {
        let mut w = [0u64; 80];
        for i in 0..16 {
            w[i] = u64::from_be_bytes(bloco[i * 8..i * 8 + 8].try_into().unwrap());
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..80 {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 64];
    for (i, x) in h.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&x.to_be_bytes());
    }
    out
}

// ------------------------------------------------------------------ corpo mod 2^255-19

/// Um número mod p em 5 pedaços de 51 bits.
#[derive(Clone, Copy)]
struct Fe([u64; 5]);

const MASCARA: u64 = (1 << 51) - 1;

impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const UM: Fe = Fe([1, 0, 0, 0, 0]);

    fn de(n: u64) -> Fe {
        Fe([n & MASCARA, n >> 51, 0, 0, 0])
    }

    fn levar(mut l: [u64; 5]) -> Fe {
        for _ in 0..2 {
            for i in 0..4 {
                l[i + 1] += l[i] >> 51;
                l[i] &= MASCARA;
            }
            l[0] += (l[4] >> 51) * 19;
            l[4] &= MASCARA;
        }
        Fe(l)
    }

    fn mais(self, o: Fe) -> Fe {
        let mut l = [0; 5];
        for i in 0..5 {
            l[i] = self.0[i] + o.0[i];
        }
        Fe::levar(l)
    }

    fn menos(self, o: Fe) -> Fe {
        // + 2p antes de tirar, para não ficar negativo.
        let dois_p = [(1u64 << 52) - 38, (1 << 52) - 2, (1 << 52) - 2, (1 << 52) - 2, (1 << 52) - 2];
        let mut l = [0; 5];
        for i in 0..5 {
            l[i] = self.0[i] + dois_p[i] - o.0[i];
        }
        Fe::levar(l)
    }

    fn vezes(self, o: Fe) -> Fe {
        let a = self.0.map(u128::from);
        let b = o.0.map(u128::from);
        let r = [
            a[0] * b[0] + 19 * (a[1] * b[4] + a[2] * b[3] + a[3] * b[2] + a[4] * b[1]),
            a[0] * b[1] + a[1] * b[0] + 19 * (a[2] * b[4] + a[3] * b[3] + a[4] * b[2]),
            a[0] * b[2] + a[1] * b[1] + a[2] * b[0] + 19 * (a[3] * b[4] + a[4] * b[3]),
            a[0] * b[3] + a[1] * b[2] + a[2] * b[1] + a[3] * b[0] + 19 * (a[4] * b[4]),
            a[0] * b[4] + a[1] * b[3] + a[2] * b[2] + a[3] * b[1] + a[4] * b[0],
        ];
        let mut c = [0u128; 5];
        let mut vai = 0u128;
        for i in 0..5 {
            let v = r[i] + vai;
            c[i] = v & u128::from(MASCARA);
            vai = v >> 51;
        }
        c[0] += vai * 19;
        c[1] += c[0] >> 51;
        c[0] &= u128::from(MASCARA);
        Fe::levar(c.map(|x| x as u64))
    }

    fn elevar(self, expoente: &[u8; 32]) -> Fe {
        let mut r = Fe::UM;
        for i in (0..256).rev() {
            r = r.vezes(r);
            if expoente[i / 8] >> (i % 8) & 1 == 1 {
                r = r.vezes(self);
            }
        }
        r
    }

    fn inversa(self) -> Fe {
        let mut e = [0xFFu8; 32];
        e[0] = 0xEB;
        e[31] = 0x7F; // p - 2
        self.elevar(&e)
    }

    fn bytes(self) -> [u8; 32] {
        let mut t = Fe::levar(self.0).0;
        // Tira p se passou dele.
        let mut q = (t[0] + 19) >> 51;
        for i in 1..5 {
            q = (t[i] + q) >> 51;
        }
        t[0] += 19 * q;
        for i in 0..4 {
            t[i + 1] += t[i] >> 51;
            t[i] &= MASCARA;
        }
        t[4] &= MASCARA;
        let w = [t[0] | t[1] << 51, t[1] >> 13 | t[2] << 38, t[2] >> 26 | t[3] << 25, t[3] >> 39 | t[4] << 12];
        let mut out = [0u8; 32];
        for i in 0..4 {
            out[i * 8..i * 8 + 8].copy_from_slice(&w[i].to_le_bytes());
        }
        out
    }

    fn igual(self, o: Fe) -> bool {
        self.bytes() == o.bytes()
    }
}

// ------------------------------------------------------------------ a curva

#[derive(Clone, Copy)]
struct Ponto {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

struct Curva {
    d2: Fe,
    base: Ponto,
}

fn curva() -> Curva {
    let d = Fe::ZERO.menos(Fe::de(121665)).vezes(Fe::de(121666).inversa());
    let y = Fe::de(4).vezes(Fe::de(5).inversa());
    // x² = (y² - 1) / (d y² + 1); a raiz por (p+3)/8, corrigida por √-1.
    let y2 = y.vezes(y);
    let x2 = y2.menos(Fe::UM).vezes(d.vezes(y2).mais(Fe::UM).inversa());
    let mut e = [0xFFu8; 32];
    e[0] = 0xFE;
    e[31] = 0x0F; // (p + 3) / 8
    let mut x = x2.elevar(&e);
    if !x.vezes(x).igual(x2) {
        let mut e = [0xFFu8; 32];
        e[0] = 0xFB;
        e[31] = 0x1F; // (p - 1) / 4
        x = x.vezes(Fe::de(2).elevar(&e));
    }
    if x.bytes()[0] & 1 == 1 {
        x = Fe::ZERO.menos(x);
    }
    Curva { d2: d.mais(d), base: Ponto { x, y, z: Fe::UM, t: x.vezes(y) } }
}

impl Curva {
    fn somar(&self, p: Ponto, q: Ponto) -> Ponto {
        let a = p.y.menos(p.x).vezes(q.y.menos(q.x));
        let b = p.y.mais(p.x).vezes(q.y.mais(q.x));
        let c = p.t.vezes(self.d2).vezes(q.t);
        let d = p.z.mais(p.z).vezes(q.z);
        let (e, f, g, h) = (b.menos(a), d.menos(c), d.mais(c), b.mais(a));
        Ponto { x: e.vezes(f), y: g.vezes(h), t: e.vezes(h), z: f.vezes(g) }
    }

    fn vezes_base(&self, n: &[u8; 32]) -> [u8; 32] {
        let mut r = Ponto { x: Fe::ZERO, y: Fe::UM, z: Fe::UM, t: Fe::ZERO };
        for i in (0..256).rev() {
            r = self.somar(r, r);
            if n[i / 8] >> (i % 8) & 1 == 1 {
                r = self.somar(r, self.base);
            }
        }
        let zi = r.z.inversa();
        let mut out = r.y.vezes(zi).bytes();
        out[31] |= (r.x.vezes(zi).bytes()[0] & 1) << 7;
        out
    }
}

// ------------------------------------------------------------------ escalares mod L

const L: [u64; 4] = [0x5812631a5cf5d3ed, 0x14def9dea2f79cd6, 0, 0x1000000000000000];

fn maior_ou_igual(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

fn tirar(a: &mut [u64; 4], b: &[u64; 4]) {
    let mut emprestimo = 0u64;
    for i in 0..4 {
        let (v, e1) = a[i].overflowing_sub(b[i]);
        let (v, e2) = v.overflowing_sub(emprestimo);
        a[i] = v;
        emprestimo = u64::from(e1 || e2);
    }
}

/// Um número de até 512 bits (bytes em little-endian) mod L.
fn mod_l(n: &[u8]) -> [u64; 4] {
    let mut r = [0u64; 4];
    for i in (0..n.len() * 8).rev() {
        // r = 2r + bit; r < L < 2^253, então não estoura.
        for j in (1..4).rev() {
            r[j] = r[j] << 1 | r[j - 1] >> 63;
        }
        r[0] = r[0] << 1 | u64::from(n[i / 8] >> (i % 8) & 1);
        if maior_ou_igual(&r, &L) {
            tirar(&mut r, &L);
        }
    }
    r
}

fn bytes_de(n: &[u64; 4]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[i * 8..i * 8 + 8].copy_from_slice(&n[i].to_le_bytes());
    }
    out
}

/// (r + k·a) mod L.
fn s_da_assinatura(r: &[u64; 4], k: &[u64; 4], a: &[u8; 32]) -> [u8; 32] {
    let a: [u64; 4] = std::array::from_fn(|i| u64::from_le_bytes(a[i * 8..i * 8 + 8].try_into().unwrap()));
    let mut produto = [0u64; 8];
    for i in 0..4 {
        let mut vai = 0u128;
        for j in 0..4 {
            let v = u128::from(produto[i + j]) + u128::from(k[i]) * u128::from(a[j]) + vai;
            produto[i + j] = v as u64;
            vai = v >> 64;
        }
        produto[i + 4] = vai as u64;
    }
    let mut pb = [0u8; 64];
    for i in 0..8 {
        pb[i * 8..i * 8 + 8].copy_from_slice(&produto[i].to_le_bytes());
    }
    let ka = mod_l(&pb);
    let mut soma = [0u64; 4];
    let mut vai = 0u128;
    for i in 0..4 {
        let v = u128::from(r[i]) + u128::from(ka[i]) + vai;
        soma[i] = v as u64;
        vai = v >> 64;
    }
    if maior_ou_igual(&soma, &L) {
        tirar(&mut soma, &L);
    }
    bytes_de(&soma)
}

// ------------------------------------------------------------------ assinar

/// A chave pública da semente de 32 bytes.
pub fn publica(semente: &[u8; 32]) -> [u8; 32] {
    let h = sha512(semente);
    curva().vezes_base(&escalar(&h))
}

fn escalar(h: &[u8; 64]) -> [u8; 32] {
    let mut a: [u8; 32] = h[..32].try_into().unwrap();
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    a
}

/// A assinatura (64 bytes) de `mensagem` com a semente.
pub fn assinar(semente: &[u8; 32], mensagem: &[u8]) -> [u8; 64] {
    let c = curva();
    let h = sha512(semente);
    let a = escalar(&h);
    let publica = c.vezes_base(&a);
    let r = mod_l(&sha512(&[&h[32..], mensagem].concat()));
    let rb = c.vezes_base(&bytes_de(&r));
    let k = mod_l(&sha512(&[&rb[..], &publica[..], mensagem].concat()));
    let s = s_da_assinatura(&r, &k, &a);
    let mut out = [0u8; 64];
    out[..32].copy_from_slice(&rb);
    out[32..].copy_from_slice(&s);
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn de_hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn sha512_abc() {
        assert_eq!(
            hex(&sha512(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hex(&sha512(b"")),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
    }

    #[test]
    fn rfc8032_teste_1() {
        let semente: [u8; 32] = de_hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60").try_into().unwrap();
        assert_eq!(hex(&publica(&semente)), "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        assert_eq!(
            hex(&assinar(&semente, b"")),
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        );
    }

    #[test]
    fn rfc8032_teste_2() {
        let semente: [u8; 32] = de_hex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb").try_into().unwrap();
        assert_eq!(hex(&publica(&semente)), "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c");
        assert_eq!(
            hex(&assinar(&semente, &[0x72])),
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
        );
    }
}
