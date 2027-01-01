//! PLY scalar header parser. Keep the original bytes in the container.
use super::Result;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}
impl Scalar {
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return Err(format!("unsupported PLY type {s}")),
        })
    }
    pub fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::F64 => 8,
            _ => 4,
        }
    }
}
pub struct Property {
    pub name: String,
    pub kind: Scalar,
}
pub struct Header {
    pub count: u64,
    pub properties: Vec<Property>,
}
impl Header {
    pub fn property(&self, k: &str) -> Option<usize> {
        self.properties.iter().position(|f| f.name == k)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(bytes).map_err(|_| "invalid PLY header encoding")?;
        let mut lines = text.lines();
        if lines.next() != Some("ply") || !text.ends_with('\n') || text.contains('\0') {
            return Err("invalid PLY header".into());
        }
        let mut format = false;
        let mut h = Self {
            count: 0,
            properties: vec![],
        };
        while let Some(line) = lines.next() {
            let mut tokens = line.split_ascii_whitespace();
            match tokens.next() {
                None | Some("comment" | "obj_info") => continue,
                Some("format")
                    if !format
                        && tokens.next() == Some("binary_little_endian")
                        && tokens.next() == Some("1.0") =>
                {
                    format = true
                }
                Some("element") if format && h.count == 0 && tokens.next() == Some("vertex") => {
                    h.count = tokens
                        .next()
                        .ok_or("missing vertex count")?
                        .parse()
                        .map_err(|_| "invalid vertex count")?;
                    if h.count == 0 {
                        return Err("empty PLY".into());
                    }
                }
                Some("property") if h.count > 0 && h.properties.len() < 256 => {
                    let kind = Scalar::parse(tokens.next().ok_or("missing PLY type")?)?;
                    let name = tokens.next().ok_or("missing property name")?;
                    if h.property(name).is_some() {
                        return Err("duplicate PLY property".into());
                    }
                    h.properties.push(Property {
                        name: name.to_owned(),
                        kind,
                    });
                }
                Some("end_header")
                    if tokens.next().is_none() && h.count > 0 && lines.next().is_none() =>
                {
                    return Ok(h);
                }
                _ => {
                    return Err(
                        "expected binary_little_endian 1.0 PLY with one scalar vertex element"
                            .into(),
                    );
                }
            }
            if tokens.next().is_some() {
                return Err("unexpected PLY header field".into());
            }
        }
        Err("missing end_header".into())
    }
}
pub fn field(h: &Header, names: &[&str]) -> Result<Option<usize>> {
    let mut hits = names.iter().filter_map(|k| h.property(k));
    let value = hits.next();
    if hits.next().is_some() {
        return Err(format!("ambiguous properties: {names:?}"));
    }
    Ok(value)
}
pub fn label_index(h: &Header) -> Result<Option<usize>> {
    let i = field(
        h,
        &[
            "label",
            "semantic",
            "semantic_label",
            "class",
            "class_id",
            "classification",
        ],
    )?;
    if i.is_some_and(|i| matches!(h.properties[i].kind, Scalar::F32 | Scalar::F64)) {
        return Err("expected integer label".into());
    }
    Ok(i)
}
pub enum Identity {
    Row,
    Pair(usize, usize),
    Single(usize),
}
impl Identity {
    pub fn resolve(h: &Header) -> Result<Self> {
        let mut result = Self::Row;
        for (lo, hi) in [
            ("source_index_low", "source_index_high"),
            ("edit_address_low", "edit_address_high"),
        ] {
            match (h.property(lo), h.property(hi)) {
                (Some(a), Some(b))
                    if h.properties[a].kind == Scalar::U32
                        && h.properties[b].kind == Scalar::U32 =>
                {
                    if lo == "source_index_low" {
                        result = Self::Pair(a, b)
                    }
                }
                (None, None) => (),
                _ => return Err(format!("expected paired uint32 {lo}, {hi}")),
            }
        }
        if let Some(i) = field(
            h,
            &[
                "source_index",
                "sourceIndex",
                "source_idx",
                "original_index",
            ],
        )? {
            if matches!(h.properties[i].kind, Scalar::F32 | Scalar::F64) {
                return Err("expected integer source ID".into());
            }
            if matches!(result, Self::Row) {
                result = Self::Single(i)
            }
        }
        Ok(result)
    }
}
