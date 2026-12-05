const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

pub fn encode_jpeg_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "JPEG dimensions overflow".to_string())?;
    if rgba.len() != expected {
        return Err("RGBA buffer size mismatch".to_string());
    }
    if width == 0 || height == 0 || width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
        return Err("JPEG dimensions out of bounds".to_string());
    }

    let q_lum = build_quant_table(quality, false);
    let q_chr = build_quant_table(quality, true);
    let cos_tbl = build_dct_cos_table();

    let mcu_w = (width as usize).div_ceil(8);
    let mcu_h = (height as usize).div_ceil(8);

    // Pass 1: Gather DC & AC symbol frequencies across all 8x8 blocks (zero extra pixel RAM)
    let mut freq_dc_lum = [0u32; 16];
    let mut freq_dc_chr = [0u32; 16];
    let mut freq_ac_lum = [0u32; 256];
    let mut freq_ac_chr = [0u32; 256];

    let mut prev_dc = [0i16; 3];
    for by in 0..mcu_h {
        for bx in 0..mcu_w {
            let (yb, cbb, crb) = extract_ycbcr_block(rgba, width, height, bx * 8, by * 8);
            let yq = fdct_quantize(&yb, &q_lum, &cos_tbl);
            let cbq = fdct_quantize(&cbb, &q_chr, &cos_tbl);
            let crq = fdct_quantize(&crb, &q_chr, &cos_tbl);

            tally_block(&yq, &mut prev_dc[0], &mut freq_dc_lum, &mut freq_ac_lum);
            tally_block(&cbq, &mut prev_dc[1], &mut freq_dc_chr, &mut freq_ac_chr);
            tally_block(&crq, &mut prev_dc[2], &mut freq_dc_chr, &mut freq_ac_chr);
        }
    }

    let h_dc_lum = HuffTable::from_freqs(&freq_dc_lum);
    let h_dc_chr = HuffTable::from_freqs(&freq_dc_chr);
    let h_ac_lum = HuffTable::from_freqs(&freq_ac_lum);
    let h_ac_chr = HuffTable::from_freqs(&freq_ac_chr);

    // Emit JFIF / Baseline SOF0 headers
    let mut out = Vec::with_capacity((width as usize * height as usize) / 4);
    out.extend_from_slice(&[0xFF, 0xD8]); // SOI
    write_app0(&mut out);
    write_dqt(&mut out, 0, &q_lum);
    write_dqt(&mut out, 1, &q_chr);
    write_sof0(&mut out, width as u16, height as u16);
    h_dc_lum.write_dht(&mut out, 0x00);
    h_dc_chr.write_dht(&mut out, 0x01);
    h_ac_lum.write_dht(&mut out, 0x10);
    h_ac_chr.write_dht(&mut out, 0x11);
    write_sos(&mut out);

    // Pass 2: Entropy-encode blocks using the tailored canonical Huffman tables
    let mut bw = BitWriter::default();
    let mut enc_dc = [0i16; 3];
    for by in 0..mcu_h {
        for bx in 0..mcu_w {
            let (yb, cbb, crb) = extract_ycbcr_block(rgba, width, height, bx * 8, by * 8);
            let yq = fdct_quantize(&yb, &q_lum, &cos_tbl);
            let cbq = fdct_quantize(&cbb, &q_chr, &cos_tbl);
            let crq = fdct_quantize(&crb, &q_chr, &cos_tbl);

            encode_block(&yq, &mut enc_dc[0], &h_dc_lum, &h_ac_lum, &mut bw, &mut out);
            encode_block(&cbq, &mut enc_dc[1], &h_dc_chr, &h_ac_chr, &mut bw, &mut out);
            encode_block(&crq, &mut enc_dc[2], &h_dc_chr, &h_ac_chr, &mut bw, &mut out);
        }
    }
    bw.flush(&mut out);
    out.extend_from_slice(&[0xFF, 0xD9]); // EOI
    Ok(out)
}

fn build_quant_table(quality: u8, chroma: bool) -> [u8; 64] {
    let q = quality.clamp(5, 100) as f32;
    let scale = if q < 50.0 {
        50.0 / q
    } else {
        (100.0 - q) / 50.0
    };
    let mut out = [1u8; 64];
    for r in 0..8 {
        for c in 0..8 {
            let freq = (r + c) as f32;
            let diag = (r * c) as f32;
            let base = if chroma {
                16.0 + freq * 9.5 + diag * 3.0
            } else {
                10.0 + freq * 5.2 + diag * 1.4
            };
            let val = (base * scale.max(0.04)).round().clamp(1.0, 255.0) as u8;
            out[r * 8 + c] = val;
        }
    }
    out
}

fn build_dct_cos_table() -> [[f32; 8]; 8] {
    let mut tbl = [[0.0f32; 8]; 8];
    let pi_16 = std::f32::consts::PI / 16.0;
    for u in 0..8 {
        let cu = if u == 0 {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        for x in 0..8 {
            tbl[u][x] = 0.5 * cu * ((2 * x + 1) as f32 * (u as f32) * pi_16).cos();
        }
    }
    tbl
}

fn extract_ycbcr_block(
    rgba: &[u8],
    width: u32,
    height: u32,
    x0: usize,
    y0: usize,
) -> ([f32; 64], [f32; 64], [f32; 64]) {
    let mut yb = [0.0f32; 64];
    let mut cbb = [0.0f32; 64];
    let mut crb = [0.0f32; 64];
    let max_x = width as usize - 1;
    let max_y = height as usize - 1;

    for r in 0..8 {
        let py = (y0 + r).min(max_y);
        for c in 0..8 {
            let px = (x0 + c).min(max_x);
            let idx = (py * (width as usize) + px) * 4;
            let rf = f32::from(rgba[idx]);
            let gf = f32::from(rgba[idx + 1]);
            let bf = f32::from(rgba[idx + 2]);
            let i = r * 8 + c;
            yb[i] = (0.299 * rf + 0.587 * gf + 0.114 * bf) - 128.0;
            cbb[i] = -0.168736 * rf - 0.331264 * gf + 0.5 * bf;
            crb[i] = 0.5 * rf - 0.418688 * gf - 0.081312 * bf;
        }
    }
    (yb, cbb, crb)
}

fn fdct_quantize(block: &[f32; 64], quant: &[u8; 64], cos_tbl: &[[f32; 8]; 8]) -> [i16; 64] {
    let mut tmp = [0.0f32; 64];
    for r in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0f32;
            for x in 0..8 {
                sum += block[r * 8 + x] * cos_tbl[v][x];
            }
            tmp[r * 8 + v] = sum;
        }
    }
    let mut zz = [0i16; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0f32;
            for y in 0..8 {
                sum += tmp[y * 8 + v] * cos_tbl[u][y];
            }
            let pos = u * 8 + v;
            let q = f32::from(quant[pos]);
            zz[ZIGZAG_INV[pos]] = (sum / q).round().clamp(-2047.0, 2047.0) as i16;
        }
    }
    zz
}

const ZIGZAG_INV: [usize; 64] = {
    let mut inv = [0usize; 64];
    let mut i = 0;
    while i < 64 {
        inv[ZIGZAG[i]] = i;
        i += 1;
    }
    inv
};

fn category_and_bits(val: i16) -> (u8, u16) {
    if val == 0 {
        return (0, 0);
    }
    if val > 0 {
        let u = val as u16;
        let cat = (16 - u.leading_zeros()) as u8;
        (cat, u)
    } else {
        let abs = val.unsigned_abs();
        let cat = (16 - abs.leading_zeros()) as u8;
        let mask = (1u16 << cat) - 1;
        (cat, mask ^ abs)
    }
}

fn tally_block(
    zz: &[i16; 64],
    prev_dc: &mut i16,
    freq_dc: &mut [u32; 16],
    freq_ac: &mut [u32; 256],
) {
    let diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, _) = category_and_bits(diff);
    freq_dc[usize::from(dc_cat)] += 1;

    let mut last_nz = 63usize;
    while last_nz > 0 && zz[last_nz] == 0 {
        last_nz -= 1;
    }
    if last_nz == 0 {
        freq_ac[0x00] += 1;
        return;
    }
    let mut zeros = 0usize;
    for &coeff in &zz[1..=last_nz] {
        if coeff == 0 {
            zeros += 1;
            if zeros == 16 {
                freq_ac[0xF0] += 1;
                zeros = 0;
            }
        } else {
            let (cat, _) = category_and_bits(coeff);
            let sym = ((zeros as u8) << 4) | cat;
            freq_ac[usize::from(sym)] += 1;
            zeros = 0;
        }
    }
    if last_nz < 63 {
        freq_ac[0x00] += 1;
    }
}

fn encode_block(
    zz: &[i16; 64],
    prev_dc: &mut i16,
    h_dc: &HuffTable,
    h_ac: &HuffTable,
    bw: &mut BitWriter,
    out: &mut Vec<u8>,
) {
    let diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = category_and_bits(diff);
    h_dc.emit(dc_cat, bw, out);
    if dc_cat > 0 {
        bw.push_bits(dc_bits, dc_cat, out);
    }

    let mut last_nz = 63usize;
    while last_nz > 0 && zz[last_nz] == 0 {
        last_nz -= 1;
    }
    if last_nz == 0 {
        h_ac.emit(0x00, bw, out);
        return;
    }
    let mut zeros = 0usize;
    for &coeff in &zz[1..=last_nz] {
        if coeff == 0 {
            zeros += 1;
            if zeros == 16 {
                h_ac.emit(0xF0, bw, out);
                zeros = 0;
            }
        } else {
            let (cat, bits) = category_and_bits(coeff);
            let sym = ((zeros as u8) << 4) | cat;
            h_ac.emit(sym, bw, out);
            bw.push_bits(bits, cat, out);
            zeros = 0;
        }
    }
    if last_nz < 63 {
        h_ac.emit(0x00, bw, out);
    }
}

struct HuffTable {
    bits: [u8; 16],
    vals: Vec<u8>,
    codes: [(u16, u8); 256],
}

impl HuffTable {
    /// Builds a length-limited (`<= 16` bits) canonical JPEG Huffman table from symbol frequencies.
    fn from_freqs(freqs: &[u32]) -> Self {
        let mut active: Vec<(usize, u32)> = freqs
            .iter()
            .enumerate()
            .filter_map(|(s, &f)| (f > 0).then_some((s, f)))
            .collect();
        if active.is_empty() {
            active.push((0, 1));
        }

        // Include one dummy symbol (`256`) at frequency 1 so no valid symbol receives an all-1s prefix
        #[derive(Clone)]
        struct Node {
            freq: u64,
            sym: Option<usize>,
            left: Option<usize>,
            right: Option<usize>,
        }
        let mut nodes = Vec::with_capacity(active.len() * 2 + 2);
        let mut pool = Vec::with_capacity(active.len() + 1);
        for &(s, f) in &active {
            let id = nodes.len();
            nodes.push(Node {
                freq: u64::from(f),
                sym: Some(s),
                left: None,
                right: None,
            });
            pool.push(id);
        }
        let dummy_id = nodes.len();
        nodes.push(Node {
            freq: 1,
            sym: Some(256),
            left: None,
            right: None,
        });
        pool.push(dummy_id);

        while pool.len() > 1 {
            pool.sort_by(|&a, &b| nodes[b].freq.cmp(&nodes[a].freq));
            let a = pool.pop().unwrap();
            let b = pool.pop().unwrap();
            let parent = nodes.len();
            nodes.push(Node {
                freq: nodes[a].freq + nodes[b].freq,
                sym: None,
                left: Some(a),
                right: Some(b),
            });
            pool.push(parent);
        }

        let mut depths = [0u8; 257];
        fn walk_depths(nodes: &[Node], idx: usize, d: u8, depths: &mut [u8; 257]) {
            if let Some(s) = nodes[idx].sym {
                depths[s] = d.max(1);
            } else {
                if let Some(l) = nodes[idx].left {
                    walk_depths(nodes, l, d + 1, depths);
                }
                if let Some(r) = nodes[idx].right {
                    walk_depths(nodes, r, d + 1, depths);
                }
            }
        }
        walk_depths(&nodes, pool[0], 0, &mut depths);

        let mut raw_bits = [0i32; 33];
        for &s in active.iter().map(|(s, _)| s).chain(std::iter::once(&256)) {
            let d = usize::from(depths[s]).min(32);
            raw_bits[d] += 1;
        }

        // Limit maximum code length to 16 bits (JPEG Kraft tree balancing)
        for i in (17..=32).rev() {
            while raw_bits[i] > 0 {
                let mut j = i - 2;
                while j > 0 && raw_bits[j] == 0 {
                    j -= 1;
                }
                raw_bits[i] -= 2;
                raw_bits[i - 1] += 1;
                raw_bits[j + 1] += 2;
                raw_bits[j] -= 1;
            }
        }

        // Remove the deepest slot reserved for the dummy symbol
        let mut max_len = 16usize;
        while max_len > 1 && raw_bits[max_len] == 0 {
            max_len -= 1;
        }
        raw_bits[max_len] -= 1;

        let mut bits = [0u8; 16];
        for len in 1..=16 {
            bits[len - 1] = raw_bits[len].max(0) as u8;
        }

        // Sort real symbols by descending frequency so highest-frequency gets shortest codes
        active.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let vals: Vec<u8> = active.iter().map(|&(s, _)| s as u8).collect();

        let mut codes = [(0u16, 0u8); 256];
        let mut code = 0u16;
        let mut v_idx = 0usize;
        for (len_idx, &count) in bits.iter().enumerate() {
            let bit_len = (len_idx + 1) as u8;
            for _ in 0..count {
                if v_idx < vals.len() {
                    codes[usize::from(vals[v_idx])] = (code, bit_len);
                    v_idx += 1;
                    code += 1;
                }
            }
            code <<= 1;
        }

        Self { bits, vals, codes }
    }

    fn emit(&self, sym: u8, bw: &mut BitWriter, out: &mut Vec<u8>) {
        let (code, len) = self.codes[usize::from(sym)];
        bw.push_bits(code, len, out);
    }

    fn write_dht(&self, out: &mut Vec<u8>, class_and_id: u8) {
        let len = 2 + 1 + 16 + self.vals.len();
        out.extend_from_slice(&[0xFF, 0xC4]);
        out.extend_from_slice(&(len as u16).to_be_bytes());
        out.push(class_and_id);
        out.extend_from_slice(&self.bits);
        out.extend_from_slice(&self.vals);
    }
}

#[derive(Default)]
struct BitWriter {
    buf: u32,
    count: u8,
}

impl BitWriter {
    fn push_bits(&mut self, val: u16, n: u8, out: &mut Vec<u8>) {
        if n == 0 {
            return;
        }
        let mask = if n == 16 { 0xFFFF } else { (1u32 << n) - 1 };
        self.buf = (self.buf << n) | (u32::from(val) & mask);
        self.count += n;
        while self.count >= 8 {
            self.count -= 8;
            let byte = ((self.buf >> self.count) & 0xFF) as u8;
            out.push(byte);
            if byte == 0xFF {
                out.push(0x00);
            }
        }
    }

    fn flush(&mut self, out: &mut Vec<u8>) {
        if self.count > 0 {
            let pad = 8 - self.count;
            let ones = (1u16 << pad) - 1;
            self.push_bits(ones, pad, out);
        }
    }
}

fn write_app0(out: &mut Vec<u8>) {
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ]);
}

fn write_dqt(out: &mut Vec<u8>, table_id: u8, table: &[u8; 64]) {
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, table_id]);
    for &zz in &ZIGZAG {
        out.push(table[zz]);
    }
}

fn write_sof0(out: &mut Vec<u8>, w: u16, h: u16) {
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    out.extend_from_slice(&h.to_be_bytes());
    out.extend_from_slice(&w.to_be_bytes());
    out.extend_from_slice(&[
        3, // 3 components (Y, Cb, Cr) 4:4:4
        1, 0x11, 0, // Y: 1x1, Q0
        2, 0x11, 1, // Cb: 1x1, Q1
        3, 0x11, 1, // Cr: 1x1, Q1
    ]);
}

fn write_sos(out: &mut Vec<u8>) {
    out.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0,
    ]);
}
