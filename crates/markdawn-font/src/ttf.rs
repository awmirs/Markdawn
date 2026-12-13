
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutlineCmd {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    QuadTo(f32, f32, f32, f32),
    Close,
}

#[derive(Debug, Clone)]
pub struct TtfFace {
    pub raw: Vec<u8>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub bbox: [i16; 4],
    pub num_glyphs: u16,
    pub index_to_loc_format: i16,
    pub advances: Vec<u16>,
    pub lsbs: Vec<i16>,
    pub cmap_offset: usize,
    pub cmap_format: u16,
    pub loca_offset: usize,
    pub glyf_offset: usize,
    pub kern_pairs: Vec<((u16, u16), i16)>,
    pub ps_name: String,
}

impl TtfFace {
    pub fn parse(raw: Vec<u8>) -> Result<Self, &'static str> {
        if raw.len() < 12 {
            return Err("ttf too short");
        }
        let num_tables = read_u16(&raw, 4)?;
        let mut tables = BTreeMap::new();
        for idx in 0..usize::from(num_tables) {
            let rec = 12 + idx * 16;
            if rec + 16 > raw.len() {
                return Err("truncated sfnt directory");
            }
            let tag = [raw[rec], raw[rec + 1], raw[rec + 2], raw[rec + 3]];
            let offset = read_u32(&raw, rec + 8)? as usize;
            let length = read_u32(&raw, rec + 12)? as usize;
            if offset.checked_add(length).is_none_or(|end| end > raw.len()) {
                return Err("table out of bounds");
            }
            tables.insert(tag, (offset, length));
        }

        let &(head_off, head_len) = tables.get(b"head").ok_or("missing head")?;
        if head_len < 54 {
            return Err("invalid head");
        }
        let units_per_em = read_u16(&raw, head_off + 18)?;
        if units_per_em == 0 {
            return Err("zero units_per_em");
        }
        let bbox = [
            read_i16(&raw, head_off + 36)?,
            read_i16(&raw, head_off + 38)?,
            read_i16(&raw, head_off + 40)?,
            read_i16(&raw, head_off + 42)?,
        ];
        let index_to_loc_format = read_i16(&raw, head_off + 50)?;

        let &(hhea_off, hhea_len) = tables.get(b"hhea").ok_or("missing hhea")?;
        if hhea_len < 36 {
            return Err("invalid hhea");
        }
        let ascender = read_i16(&raw, hhea_off + 4)?;
        let descender = read_i16(&raw, hhea_off + 6)?;
        let line_gap = read_i16(&raw, hhea_off + 8)?;
        let num_h_metrics = read_u16(&raw, hhea_off + 34)?;

        let &(maxp_off, maxp_len) = tables.get(b"maxp").ok_or("missing maxp")?;
        if maxp_len < 6 {
            return Err("invalid maxp");
        }
        let num_glyphs = read_u16(&raw, maxp_off + 4)?;

        let &(hmtx_off, hmtx_len) = tables.get(b"hmtx").ok_or("missing hmtx")?;
        let mut advances = Vec::with_capacity(usize::from(num_glyphs));
        let mut lsbs = Vec::with_capacity(usize::from(num_glyphs));
        let mut last_adv = 0u16;
        for g in 0..usize::from(num_glyphs) {
            if g < usize::from(num_h_metrics) {
                let off = hmtx_off + g * 4;
                if off + 4 > hmtx_off + hmtx_len {
                    break;
                }
                last_adv = read_u16(&raw, off)?;
                advances.push(last_adv);
                lsbs.push(read_i16(&raw, off + 2)?);
            } else {
                advances.push(last_adv);
                let lsb_off = hmtx_off
                    + usize::from(num_h_metrics) * 4
                    + (g - usize::from(num_h_metrics)) * 2;
                let lsb = if lsb_off + 2 <= hmtx_off + hmtx_len {
                    read_i16(&raw, lsb_off)?
                } else {
                    0
                };
                lsbs.push(lsb);
            }
        }

        let &(cmap_tbl_off, _) = tables.get(b"cmap").ok_or("missing cmap")?;
        let (cmap_offset, cmap_format) = select_cmap_subtable(&raw, cmap_tbl_off)?;

        let loca_offset = tables.get(b"loca").map_or(0, |&(o, _)| o);
        let glyf_offset = tables.get(b"glyf").map_or(0, |&(o, _)| o);

        let kern_pairs = tables
            .get(b"kern")
            .map(|&(o, l)| parse_kern(&raw[o..o + l]))
            .unwrap_or_default();

        let ps_name = tables
            .get(b"name")
            .and_then(|&(o, l)| parse_postscript_name(&raw[o..o + l]))
            .unwrap_or_else(|| "EmbeddedTTF".to_string());

        Ok(Self {
            raw,
            units_per_em,
            ascender,
            descender,
            line_gap,
            bbox,
            num_glyphs,
            index_to_loc_format,
            advances,
            lsbs,
            cmap_offset,
            cmap_format,
            loca_offset,
            glyf_offset,
            kern_pairs,
            ps_name,
        })
    }

    pub fn glyph_index(&self, ch: char) -> u16 {
        let cp = ch as u32;
        match self.cmap_format {
            12 => lookup_cmap_12(&self.raw, self.cmap_offset, cp).unwrap_or(0),
            4 => lookup_cmap_4(&self.raw, self.cmap_offset, cp).unwrap_or(0),
            _ => 0,
        }
    }

    pub fn advance_units(&self, glyph_id: u16) -> u16 {
        self.advances
        .get(usize::from(glyph_id))
        .copied()
        .unwrap_or_else(|| self.advances.last().copied().unwrap_or(500))
    }

    pub fn kerning_units(&self, left: u16, right: u16) -> i16 {
        self.kern_pairs
            .binary_search_by_key(&(left, right), |&(k, _)| k)
            .ok()
            .map_or(0, |idx| self.kern_pairs[idx].1)
    }

    pub fn glyph_outline(&self, glyph_id: u16) -> Vec<OutlineCmd> {
        let mut out = Vec::new();
        if self.loca_offset == 0 || self.glyf_offset == 0 {
            return out;
        }
        self.collect_glyph_outline(glyph_id, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0, &mut out);
        out
    }

    fn glyph_data_range(&self, glyph_id: u16) -> Option<(usize, usize)> {
        let g = usize::from(glyph_id);
        if g >= usize::from(self.num_glyphs) {
            return None;
        }
        let (start_rel, end_rel) = if self.index_to_loc_format == 0 {
            let s = usize::from(read_u16(&self.raw, self.loca_offset + g * 2).ok()?) * 2;
            let e = usize::from(read_u16(&self.raw, self.loca_offset + (g + 1) * 2).ok()?) * 2;
            (s, e)
        } else {
            let s = read_u32(&self.raw, self.loca_offset + g * 4).ok()? as usize;
            let e = read_u32(&self.raw, self.loca_offset + (g + 1) * 4).ok()? as usize;
            (s, e)
        };
        if end_rel <= start_rel {
            return None;
        }
        let abs_start = self.glyf_offset.checked_add(start_rel)?;
        let abs_end = self.glyf_offset.checked_add(end_rel)?;
        (abs_end <= self.raw.len()).then_some((abs_start, abs_end))
    }

    fn collect_glyph_outline(
        &self,
        glyph_id: u16,
        xf: [f32; 6],
        depth: u8,
        out: &mut Vec<OutlineCmd>,
    ) {
        if depth > 8 {
            return;
        }
        let Some((start, end)) = self.glyph_data_range(glyph_id) else {
            return;
        };
        let slice = &self.raw[start..end];
        if slice.len() < 10 {
            return;
        }
        let Ok(n_contours) = read_i16(slice, 0) else {
            return;
        };
        if n_contours >= 0 {
            parse_simple_glyph(slice, n_contours as usize, xf, out);
        } else {
            self.parse_compound_glyph(slice, xf, depth, out);
        }
    }

    fn parse_compound_glyph(
        &self,
        slice: &[u8],
        parent_xf: [f32; 6],
        depth: u8,
        out: &mut Vec<OutlineCmd>,
    ) {
        const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
        const ARGS_ARE_XY_VALUES: u16 = 0x0002;
        const WE_HAVE_A_SCALE: u16 = 0x0008;
        const MORE_COMPONENTS: u16 = 0x0020;
        const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
        const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;

        let mut p = 10usize;
        loop {
            let Ok(flags) = read_u16(slice, p) else {
                break;
            };
            let Ok(child_gid) = read_u16(slice, p + 2) else {
                break;
            };
            p += 4;

            let (dx, dy) = if flags & ARG_1_AND_2_ARE_WORDS != 0 {
                let a = read_i16(slice, p).unwrap_or(0) as f32;
                let b = read_i16(slice, p + 2).unwrap_or(0) as f32;
                p += 4;
                if flags & ARGS_ARE_XY_VALUES != 0 {
                    (a, b)
                } else {
                    (0.0, 0.0)
                }
            } else {
                let a = slice.get(p).map_or(0, |&v| v as i8) as f32;
                let b = slice.get(p + 1).map_or(0, |&v| v as i8) as f32;
                p += 2;
                if flags & ARGS_ARE_XY_VALUES != 0 {
                    (a, b)
                } else {
                    (0.0, 0.0)
                }
            };

            let (mut a, mut b, mut c, mut d) = (1.0f32, 0.0f32, 0.0f32, 1.0f32);
            if flags & WE_HAVE_A_SCALE != 0 {
                let s = read_f2dot14(slice, p).unwrap_or(1.0);
                a = s;
                d = s;
                p += 2;
            } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
                a = read_f2dot14(slice, p).unwrap_or(1.0);
                d = read_f2dot14(slice, p + 2).unwrap_or(1.0);
                p += 4;
            } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
                a = read_f2dot14(slice, p).unwrap_or(1.0);
                b = read_f2dot14(slice, p + 2).unwrap_or(0.0);
                c = read_f2dot14(slice, p + 4).unwrap_or(0.0);
                d = read_f2dot14(slice, p + 6).unwrap_or(1.0);
                p += 8;
            }

            let combined = [
                parent_xf[0] * a + parent_xf[2] * b,
                parent_xf[1] * a + parent_xf[3] * b,
                parent_xf[0] * c + parent_xf[2] * d,
                parent_xf[1] * c + parent_xf[3] * d,
                parent_xf[0] * dx + parent_xf[2] * dy + parent_xf[4],
                parent_xf[1] * dx + parent_xf[3] * dy + parent_xf[5],
            ];
            self.collect_glyph_outline(child_gid, combined, depth + 1, out);

            if flags & MORE_COMPONENTS == 0 {
                break;
            }
        }
    }
}

fn parse_simple_glyph(
    slice: &[u8],
    n_contours: usize,
    xf: [f32; 6],
    out: &mut Vec<OutlineCmd>,
) {
    if n_contours == 0 || slice.len() < 10 + n_contours * 2 + 2 {
        return;
    }
    let mut end_pts = Vec::with_capacity(n_contours);
    for c in 0..n_contours {
        let Ok(pt) = read_u16(slice, 10 + c * 2) else {
            return;
        };
        end_pts.push(usize::from(pt));
    }
    let num_points = end_pts.last().copied().unwrap_or(0) + 1;
    let ins_len_off = 10 + n_contours * 2;
    let Ok(ins_len) = read_u16(slice, ins_len_off) else {
        return;
    };
    let mut p = ins_len_off + 2 + usize::from(ins_len);
    if p > slice.len() {
        return;
    }

    let mut flags = Vec::with_capacity(num_points);
    while flags.len() < num_points && p < slice.len() {
        let f = slice[p];
        p += 1;
        flags.push(f);
        if f & 0x08 != 0 && p < slice.len() {
            let repeat = usize::from(slice[p]);
            p += 1;
            for _ in 0..repeat {
                if flags.len() < num_points {
                    flags.push(f);
                }
            }
        }
    }
    if flags.len() < num_points {
        return;
    }

    let mut xs = Vec::with_capacity(num_points);
    let mut cur_x = 0i32;
    for &f in &flags {
        let short = f & 0x02 != 0;
        let same_or_pos = f & 0x10 != 0;
        if short {
            let dx = i32::from(*slice.get(p).unwrap_or(&0));
            p += 1;
            cur_x += if same_or_pos { dx } else { -dx };
        } else if !same_or_pos {
            let dx = i32::from(read_i16(slice, p).unwrap_or(0));
            p += 2;
            cur_x += dx;
        }
        xs.push(cur_x as f32);
    }

    let mut ys = Vec::with_capacity(num_points);
    let mut cur_y = 0i32;
    for &f in &flags {
        let short = f & 0x04 != 0;
        let same_or_pos = f & 0x20 != 0;
        if short {
            let dy = i32::from(*slice.get(p).unwrap_or(&0));
            p += 1;
            cur_y += if same_or_pos { dy } else { -dy };
        } else if !same_or_pos {
            let dy = i32::from(read_i16(slice, p).unwrap_or(0));
            p += 2;
            cur_y += dy;
        }
        ys.push(cur_y as f32);
    }

    let tx = |x: f32, y: f32| -> (f32, f32) {
        (
            xf[0] * x + xf[2] * y + xf[4],
            xf[1] * x + xf[3] * y + xf[5],
        )
    };

    let mut start_pt = 0usize;
    for end_pt in end_pts {
        if end_pt < start_pt || end_pt >= num_points {
            break;
        }
        let pts: Vec<(f32, f32, bool)> = (start_pt..=end_pt)
            .map(|idx| {
                let (px, py) = tx(xs[idx], ys[idx]);
                (px, py, flags[idx] & 0x01 != 0)
            })
            .collect();
        emit_contour(&pts, out);
        start_pt = end_pt + 1;
    }
}

fn emit_contour(pts: &[(f32, f32, bool)], out: &mut Vec<OutlineCmd>) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let first = if pts[0].2 {
        (pts[0].0, pts[0].1)
    } else if pts[n - 1].2 {
        (pts[n - 1].0, pts[n - 1].1)
    } else {
        (
            (pts[0].0 + pts[n - 1].0) * 0.5,
            (pts[0].1 + pts[n - 1].1) * 0.5,
        )
    };
    out.push(OutlineCmd::MoveTo(first.0, first.1));

    let start_idx = if pts[0].2 { 1 } else { 0 };
    let mut i = 0usize;
    while i < n {
        let idx = (start_idx + i) % n;
        let cur = pts[idx];
        if cur.2 {
            out.push(OutlineCmd::LineTo(cur.0, cur.1));
            i += 1;
        } else {
            let next = pts[(start_idx + i + 1) % n];
            if next.2 {
                out.push(OutlineCmd::QuadTo(cur.0, cur.1, next.0, next.1));
                i += 2;
            } else {
                let mid = ((cur.0 + next.0) * 0.5, (cur.1 + next.1) * 0.5);
                out.push(OutlineCmd::QuadTo(cur.0, cur.1, mid.0, mid.1));
                i += 1;
            }
        }
    }
    out.push(OutlineCmd::Close);
}

fn select_cmap_subtable(raw: &[u8], cmap_off: usize) -> Result<(usize, u16), &'static str> {
    let num_tables = read_u16(raw, cmap_off + 2)?;
    let mut fmt4 = None;
    let mut fmt12 = None;

    for i in 0..usize::from(num_tables) {
        let rec = cmap_off + 4 + i * 8;
        let plat = read_u16(raw, rec)?;
        let enc = read_u16(raw, rec + 2)?;
        let sub_off = cmap_off + read_u32(raw, rec + 4)? as usize;
        if sub_off + 4 > raw.len() {
            continue;
        }
        let fmt = read_u16(raw, sub_off)?;
        if fmt == 12 && ((plat == 3 && enc == 10) || plat == 0) {
            fmt12 = Some((sub_off, 12));
        } else if fmt == 4 && ((plat == 3 && enc == 1) || plat == 0) {
            fmt4 = Some((sub_off, 4));
        }
    }

    fmt12.or(fmt4).ok_or("no supported cmap subtable")
}

fn lookup_cmap_12(raw: &[u8], sub_off: usize, cp: u32) -> Option<u16> {
    let n_groups = read_u32(raw, sub_off + 12).ok()? as usize;
    let groups_off = sub_off + 16;
    let mut lo = 0usize;
    let mut hi = n_groups;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let off = groups_off + mid * 12;
        let start_c = read_u32(raw, off).ok()?;
        let end_c = read_u32(raw, off + 4).ok()?;
        if cp < start_c {
            hi = mid;
        } else if cp > end_c {
            lo = mid + 1;
        } else {
            let start_g = read_u32(raw, off + 8).ok()?;
            return u16::try_from(start_g + (cp - start_c)).ok();
        }
    }
    None
}

fn lookup_cmap_4(raw: &[u8], sub_off: usize, cp: u32) -> Option<u16> {
    if cp > 0xFFFF {
        return None;
    }
    let c = cp as u16;
    let seg_count = usize::from(read_u16(raw, sub_off + 6).ok()? / 2);
    let end_arr = sub_off + 14;
    let start_arr = end_arr + seg_count * 2 + 2;
    let delta_arr = start_arr + seg_count * 2;
    let range_arr = delta_arr + seg_count * 2;

    let mut lo = 0usize;
    let mut hi = seg_count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let end_c = read_u16(raw, end_arr + mid * 2).ok()?;
        if c > end_c {
            lo = mid + 1;
        } else {
            let start_c = read_u16(raw, start_arr + mid * 2).ok()?;
            if c < start_c {
                hi = mid;
            } else {
                let range_off = read_u16(raw, range_arr + mid * 2).ok()?;
                if range_off == 0 {
                    let delta = read_i16(raw, delta_arr + mid * 2).ok()?;
                    return Some((i32::from(c) + i32::from(delta)) as u16);
                }
                let ptr = range_arr + mid * 2 + usize::from(range_off) + usize::from(c - start_c) * 2;
                let gid = read_u16(raw, ptr).ok()?;
                if gid == 0 {
                    return Some(0);
                }
                let delta = read_i16(raw, delta_arr + mid * 2).ok()?;
                return Some((i32::from(gid) + i32::from(delta)) as u16);
            }
        }
    }
    None
}

fn parse_kern(slice: &[u8]) -> Vec<((u16, u16), i16)> {
    let mut pairs = Vec::new();
    if slice.len() < 4 {
        return pairs;
    }
    let n_tables = read_u16(slice, 2).unwrap_or(0);
    let mut off = 4usize;
    for _ in 0..n_tables {
        if off + 6 > slice.len() {
            break;
        }
        let len = usize::from(read_u16(slice, off + 2).unwrap_or(0));
        let cov = read_u16(slice, off + 4).unwrap_or(0);
        if cov == 1 && off + 14 <= slice.len() {
            let n_pairs = usize::from(read_u16(slice, off + 6).unwrap_or(0));
            pairs.reserve(n_pairs);
            let mut p = off + 14;
            for _ in 0..n_pairs {
                if p + 6 > slice.len() {
                    break;
                }
                if let (Ok(l), Ok(r), Ok(v)) = (
                    read_u16(slice, p),
                    read_u16(slice, p + 2),
                    read_i16(slice, p + 4),
                ) {
                    pairs.push(((l, r), v));
                }
                p += 6;
            }
        }
        if len == 0 {
            break;
        }
        off += len;
    }
    pairs.sort_unstable_by_key(|&(k, _)| k);
    pairs
}

fn parse_postscript_name(slice: &[u8]) -> Option<String> {
    if slice.len() < 6 {
        return None;
    }
    let count = usize::from(read_u16(slice, 2).ok()?);
    let str_off = usize::from(read_u16(slice, 4).ok()?);
    for i in 0..count {
        let rec = 6 + i * 12;
        if rec + 12 > slice.len() {
            break;
        }
        let plat = read_u16(slice, rec).ok()?;
        let name_id = read_u16(slice, rec + 6).ok()?;
        if name_id == 6 {
            let len = usize::from(read_u16(slice, rec + 8).ok()?);
            let off = str_off + usize::from(read_u16(slice, rec + 10).ok()?);
            let raw = slice.get(off..off + len)?;
            if plat == 3 || plat == 0 {
                let u16s: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                let s = String::from_utf16_lossy(&u16s);
                let clean: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                if !clean.is_empty() {
                    return Some(clean);
                }
            } else {
                let clean: String = raw
                    .iter()
                    .filter(|&&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    .map(|&b| b as char)
                    .collect();
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, &'static str> {
    let b = data.get(off..off + 2).ok_or("eof u16")?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn read_i16(data: &[u8], off: usize) -> Result<i16, &'static str> {
    let b = data.get(off..off + 2).ok_or("eof i16")?;
    Ok(i16::from_be_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, &'static str> {
    let b = data.get(off..off + 4).ok_or("eof u32")?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_f2dot14(data: &[u8], off: usize) -> Result<f32, &'static str> {
    Ok(f32::from(read_i16(data, off)?) / 16384.0)
}
