//! Optional decoder for a deliberately small PDF subset. Parse the xref and
//! walk the one permitted page. Never mine unreferenced bytes for quotations.
//! There is no script interpreter, file lookup, subprocess, renderer or OCR.
use anyhow::{Context, Result, bail, ensure};
use flate2::{Decompress, FlushDecompress, Status};
use std::collections::BTreeSet;

const STREAM_LIMIT: usize = 64 * 1024;
const TEXT_LIMIT: usize = 12_000;

#[derive(Clone, Copy)]
struct Tokens<'a>(&'a [u8]);

impl<'a> Tokens<'a> {
    fn next(&mut self) -> Result<&'a str> {
        self.0 = self.0.trim_ascii_start();
        let first = *self.0.first().context("unexpected end")?;
        let n = match first {
            b'<' | b'>' if self.0.get(1) == Some(&first) => 2,
            b'[' | b']' | b'(' => 1,
            _ => {
                1 + self.0[1..]
                    .iter()
                    .take_while(|&&c| !c.is_ascii_whitespace() && !b"[]<>()/".contains(&c))
                    .count()
            }
        };
        let (word, rest) = self.0.split_at(n);
        ensure!(n <= 64, "oversized token");
        self.0 = rest;
        Ok(std::str::from_utf8(word)?)
    }
    fn expect(&mut self, token: &str) -> Result<()> {
        ensure!(self.next()? == token, "unsupported syntax");
        Ok(())
    }
    fn natural(&mut self) -> Result<usize> {
        let token = self.next()?;
        ensure!(
            token.as_bytes().iter().all(u8::is_ascii_digit),
            "invalid integer"
        );
        Ok(token.parse()?)
    }
    fn reference(&mut self) -> Result<usize> {
        let n = self.natural()?;
        self.expect("0")?;
        self.expect("R")?;
        ensure!((1..=5).contains(&n), "invalid reference");
        Ok(n)
    }
    fn dictionary(
        &mut self,
        required: &[&str],
        mut field: impl FnMut(&str, &mut Self) -> Result<()>,
    ) -> Result<()> {
        self.expect("<<")?;
        let mut keys = BTreeSet::new();
        loop {
            let key = self.next()?;
            if key == ">>" {
                break;
            }
            ensure!(
                key.starts_with('/') && keys.insert(key),
                "invalid or duplicate field"
            );
            field(key, self)?;
        }
        ensure!(
            required.iter().all(|&name| keys.contains(name)),
            "missing PDF field"
        );
        Ok(())
    }
    fn end(&self) -> Result<()> {
        ensure!(self.0.trim_ascii().is_empty(), "unconsumed data");
        Ok(())
    }
    fn literal(&mut self) -> Result<String> {
        let mut result = String::new();
        while let Some((&c, rest)) = self.0.split_first() {
            self.0 = rest;
            let literal = match c {
                b')' => return Ok(result),
                b'\\' => {
                    let (&escaped, rest) = self.0.split_first().context("truncated escape")?;
                    ensure!(
                        matches!(escaped, b'(' | b')' | b'\\'),
                        "unsupported string escape"
                    );
                    self.0 = rest;
                    escaped
                }
                b' '..=b'~' if c != b'(' => c,
                _ => bail!("unsupported text encoding"),
            };
            result.push(literal as char);
            ensure!(result.len() <= TEXT_LIMIT, "text too large");
        }
        bail!("unclosed string")
    }
}

fn operators(bytes: &[u8], font: &str) -> Result<String> {
    ensure!(bytes.len() <= STREAM_LIMIT, "oversized content stream");
    let mut tokens = Tokens(bytes);
    let mut text = String::new();
    let mut active = false;
    let mut has_font = false;
    let number = |token: &str| -> Result<f32> {
        ensure!(
            token
                .bytes()
                .all(|c| c.is_ascii_digit() || b"+-.".contains(&c)),
            "unsupported operator"
        );
        let value = token.parse::<f32>()?;
        ensure!(value.abs() <= 100_000.0, "invalid coordinate");
        Ok(value)
    };
    while !tokens.0.trim_ascii_start().is_empty() {
        match tokens.next()? {
            "BT" if !active => {
                active = true;
                has_font = false;
            }
            "ET" if active => active = false,
            resource if active && resource == font => {
                ensure!(number(tokens.next()?)? > 0.0, "invalid font size");
                tokens.expect("Tf")?;
                has_font = true;
            }
            "(" if active && has_font => {
                let line = tokens.literal()?;
                tokens.expect("Tj")?;
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&line);
                ensure!(text.len() <= TEXT_LIMIT, "text too large");
            }
            "T*" if active => {}
            x if active => {
                number(x)?;
                number(tokens.next()?)?;
                tokens.expect("Td")?;
            }
            _ => bail!("unsupported page operations"),
        }
    }
    ensure!(!active && !text.trim().is_empty(), "no complete text");
    Ok(text)
}

fn object<'a>(file: &'a [u8], offsets: &[usize; 7], id: usize) -> Result<Tokens<'a>> {
    ensure!((1..=5).contains(&id), "missing object");
    let start = offsets[id];
    let end = offsets
        .iter()
        .copied()
        .filter(|&v| v > start)
        .min()
        .context("bad object offset")?;
    let mut p = Tokens(file.get(start..end).context("object outside document")?);
    ensure!(p.natural()? == id, "object mismatch");
    p.expect("0")?;
    p.expect("obj")?;
    Ok(p)
}

fn end_object(p: &mut Tokens<'_>) -> Result<()> {
    p.expect("endobj")?;
    p.end()
}

fn contents(mut p: Tokens<'_>, font: &str) -> Result<String> {
    let mut length = None;
    let mut compressed = false;
    p.dictionary(&["/Length"], |key, p| match key {
        "/Length" => {
            length = Some(p.natural()?);
            Ok(())
        }
        "/Filter" => {
            p.expect("/FlateDecode")?;
            compressed = true;
            Ok(())
        }
        _ => bail!("unsupported stream attribute"),
    })?;
    p.expect("stream")?;
    let length = length.context("missing stream length")?;
    let bytes =
        p.0.strip_prefix(b"\r\n")
            .or_else(|| p.0.strip_prefix(b"\n"))
            .context("missing stream boundary")?;
    let (stream, rest) = bytes.split_at_checked(length).context("truncated stream")?;
    p.0 = rest;
    p.expect("endstream")?;
    end_object(&mut p)?;
    if !compressed {
        return operators(stream, font);
    }
    let mut decoder = Decompress::new(true);
    let mut inflated = vec![0u8; STREAM_LIMIT + 1];
    let status = decoder.decompress(stream, &mut inflated, FlushDecompress::Finish)?;
    ensure!(
        status == Status::StreamEnd && decoder.total_in() as usize == stream.len(),
        "truncated, trailing or oversized stream"
    );
    operators(&inflated[..decoder.total_out() as usize], font)
}

/// Accept exactly one catalog, one page tree, one page, one built-in
/// Type 1 font and one direct-length stream. Reject any additional object,
/// external reference, action, encryption, font map or incremental revision.
pub(super) fn extract(file: &[u8]) -> Result<String> {
    ensure!(
        file.len() <= 2 * 1024 * 1024
            && file.starts_with(b"%PDF-1.")
            && matches!(file.get(7), Some(b'0'..=b'7'))
            && matches!(file.get(8), Some(b'\n' | b'\r')),
        "invalid document"
    );
    let marker = b"startxref";
    let tail = file
        .windows(marker.len())
        .rposition(|w| w == marker)
        .context("missing xref")?;
    let mut trailer = Tokens(&file[tail + marker.len()..]);
    let xref = trailer.natural()?;
    trailer.expect("%%EOF")?;
    trailer.end()?;
    let mut index = Tokens(file.get(xref..tail).context("bad xref")?);
    for word in ["xref", "0", "6", "0000000000", "65535", "f"] {
        index.expect(word)?;
    }
    let mut offsets = [0; 7];
    offsets[6] = xref;
    for offset in &mut offsets[1..6] {
        *offset = index.natural()?;
        ensure!(*offset > 0 && *offset < xref, "bad object offset");
        index.expect("00000")?;
        index.expect("n")?;
    }
    let start = *offsets[1..6].iter().min().context("empty xref")?;
    ensure!(
        file[..start]
            .split(|&c| c == b'\n')
            .all(|line| line.trim_ascii().is_empty() || line.starts_with(b"%")),
        "unexpected prefix"
    );
    index.expect("trailer")?;
    let (mut root, mut size) = (0, 0);
    index.dictionary(&["/Size", "/Root"], |k, p| {
        match k {
            "/Root" => root = p.reference()?,
            "/Size" => size = p.natural()?,
            _ => bail!("unsupported trailer"),
        }
        Ok(())
    })?;
    index.end()?;
    ensure!(size == 6, "invalid file size metadata");
    let mut catalog = object(file, &offsets, root)?;
    let mut pages = 0;
    catalog.dictionary(&["/Type", "/Pages"], |k, p| match k {
        "/Type" => p.expect("/Catalog"),
        "/Pages" => {
            pages = p.reference()?;
            Ok(())
        }
        _ => bail!("unsupported catalog"),
    })?;
    end_object(&mut catalog)?;
    let mut tree = object(file, &offsets, pages)?;
    let mut page = 0;
    tree.dictionary(&["/Type", "/Count", "/Kids"], |k, p| match k {
        "/Type" => p.expect("/Pages"),
        "/Count" => p.expect("1"),
        "/Kids" => {
            p.expect("[")?;
            page = p.reference()?;
            p.expect("]")
        }
        _ => bail!("unsupported page tree"),
    })?;
    end_object(&mut tree)?;
    let mut body = object(file, &offsets, page)?;
    let (mut font_id, mut stream_id, mut parent) = (0, 0, 0);
    let mut font = String::new();
    body.dictionary(
        &["/Type", "/Parent", "/Contents", "/MediaBox", "/Resources"],
        |k, p| {
            match k {
                "/Type" => p.expect("/Page")?,
                "/Parent" => parent = p.reference()?,
                "/Contents" => stream_id = p.reference()?,
                "/MediaBox" => {
                    p.expect("[")?;
                    for _ in 0..4 {
                        p.natural()?;
                    }
                    p.expect("]")?;
                }
                "/Resources" => {
                    p.expect("<<")?;
                    p.expect("/Font")?;
                    p.expect("<<")?;
                    font = p.next()?.to_owned();
                    ensure!(
                        font.starts_with('/')
                            && font.len() > 1
                            && font[1..].bytes().all(|b| b.is_ascii_alphanumeric()),
                        "unsupported resource name"
                    );
                    font_id = p.reference()?;
                    p.expect(">>")?;
                    p.expect(">>")?;
                }
                _ => bail!("unsupported page resource or action"),
            }
            Ok(())
        },
    )?;
    end_object(&mut body)?;
    ensure!(
        parent == pages
            && BTreeSet::from([root, pages, page, font_id, stream_id])
                == BTreeSet::from([1, 2, 3, 4, 5]),
        "unexpected object graph"
    );
    let mut typeface = object(file, &offsets, font_id)?;
    let mut supported = false;
    typeface.dictionary(&["/Type", "/Subtype", "/BaseFont"], |k, p| match k {
        "/Type" => p.expect("/Font"),
        "/Subtype" => p.expect("/Type1"),
        "/BaseFont" => {
            supported = matches!(p.next()?, "/Helvetica" | "/Courier" | "/Times-Roman");
            Ok(())
        }
        "/Encoding" => p.expect("/WinAnsiEncoding"),
        _ => bail!("unsupported font attributes"),
    })?;
    end_object(&mut typeface)?;
    ensure!(supported, "unsupported font");
    contents(object(file, &offsets, stream_id)?, &font)
}
