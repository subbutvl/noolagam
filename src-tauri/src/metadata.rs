//! Reading metadata from the book files themselves.
//!
//! Rust reads what is cheap to read during the scan: EPUB (OPF inside the zip),
//! AZW3/MOBI (EXTH header records) and audio tags. PDF metadata, covers and the
//! Tamil text checks need a PDF engine, so the Python utility does those after
//! the scan (see `extract.rs`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::error::{Error, Result};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Meta {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub narrators: Vec<String>,
    pub language: Option<String>,
    pub description: Option<String>,
    pub publisher: Option<String>,
    pub published: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub subjects: Vec<String>,
    pub duration_secs: Option<i64>,
    pub drm: bool,
}

/// Read what we can. An unreadable file returns an error; a file that simply
/// has no metadata returns an empty `Meta` and the filename guess is used.
pub fn read(path: &Path, format: &str) -> Result<Meta> {
    match format {
        "epub" => read_epub(path),
        "azw3" => read_mobi(path),
        "mp3" | "m4a" | "m4b" => read_audio(path),
        _ => Ok(Meta::default()),
    }
}

fn clean(s: &str) -> Option<String> {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { None } else { Some(t) }
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if !v.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
        v.push(s);
    }
}

// ---------------- EPUB ----------------

/// Font obfuscation is not DRM; anything else in encryption.xml is.
const FONT_OBFUSCATION: &[&str] = &["http://www.idpf.org/2008/embedding", "http://ns.adobe.com/pdf/enc#RC"];

fn read_epub(path: &Path) -> Result<Meta> {
    let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(|e| Error::msg(format!("not a valid EPUB: {e}")))?;
    let mut m = Meta::default();

    if let Ok(enc) = read_entry(&mut zip, "META-INF/encryption.xml") {
        if let Ok(doc) = roxmltree::Document::parse(&enc) {
            m.drm = doc
                .descendants()
                .filter(|n| n.tag_name().name() == "EncryptionMethod")
                .any(|n| !FONT_OBFUSCATION.contains(&n.attribute("Algorithm").unwrap_or("")));
        }
    }
    if zip.by_name("META-INF/rights.xml").is_ok() {
        m.drm = true;
    }

    let container = read_entry(&mut zip, "META-INF/container.xml")?;
    let cdoc = roxmltree::Document::parse(&container).map_err(|e| Error::msg(e.to_string()))?;
    let opf_path = cdoc
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")
        .and_then(|n| n.attribute("full-path"))
        .ok_or_else(|| Error::msg("EPUB has no package file"))?
        .to_string();
    let opf = read_entry(&mut zip, &opf_path)?;
    parse_opf(&opf, &mut m)?;
    Ok(m)
}

fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Result<String> {
    let mut f = zip.by_name(name).map_err(|e| Error::msg(format!("{name}: {e}")))?;
    let mut s = String::new();
    // Package files are small; cap at 4 MB so a broken file can't eat memory.
    f.by_ref().take(4 << 20).read_to_string(&mut s)?;
    Ok(s)
}

fn parse_opf(xml: &str, m: &mut Meta) -> Result<()> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| Error::msg(format!("bad package file: {e}")))?;
    let Some(meta) = doc.descendants().find(|n| n.tag_name().name() == "metadata") else {
        return Ok(());
    };
    // EPUB 3 refinements: <meta refines="#id" property="role">nrt</meta>
    let refine = |id: &str, prop: &str| -> Option<String> {
        let target = format!("#{id}");
        meta.children()
            .find(|n| n.attribute("refines") == Some(target.as_str()) && n.attribute("property") == Some(prop))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
    };
    for n in meta.children().filter(|n| n.is_element()) {
        let text = n.text().and_then(clean);
        match n.tag_name().name() {
            "title" if m.title.is_none() => m.title = text,
            "creator" => {
                let Some(name) = text else { continue };
                let role = n
                    .attributes()
                    .find(|a| a.name() == "role")
                    .map(|a| a.value().to_string())
                    .or_else(|| n.attribute("id").and_then(|id| refine(id, "role")))
                    .unwrap_or_else(|| "aut".into());
                match role.as_str() {
                    "nrt" => push_unique(&mut m.narrators, name),
                    "aut" => push_unique(&mut m.authors, name),
                    _ => {}
                }
            }
            "language" if m.language.is_none() => m.language = text.map(|l| l.to_lowercase()),
            "description" if m.description.is_none() => m.description = text.map(|t| strip_tags(&t)),
            "publisher" if m.publisher.is_none() => m.publisher = text,
            "date" if m.published.is_none() => m.published = text,
            "subject" => {
                if let Some(s) = text {
                    push_unique(&mut m.subjects, s);
                }
            }
            "meta" => {
                match (n.attribute("name"), n.attribute("content")) {
                    (Some("calibre:series"), Some(c)) => m.series = clean(c),
                    (Some("calibre:series_index"), Some(c)) => m.series_index = c.trim().parse().ok(),
                    _ => {}
                }
                if n.attribute("property") == Some("belongs-to-collection") && m.series.is_none() {
                    m.series = text;
                    if let Some(id) = n.attribute("id") {
                        m.series_index = refine(id, "group-position").and_then(|p| p.parse().ok());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Descriptions are often HTML. Keep the words only.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------- AZW3 / MOBI ----------------

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|x| u16::from_be_bytes([x[0], x[1]]))
}
fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

fn read_mobi(path: &Path) -> Result<Meta> {
    let bad = || Error::msg("not a valid AZW3 file");
    let mut f = File::open(path)?;
    let mut head = vec![0u8; 78 + 16];
    f.read_exact(&mut head).map_err(|_| bad())?;
    if &head[60..68] != b"BOOKMOBI" {
        return Err(bad());
    }
    let rec0 = be_u32(&head, 78).ok_or_else(bad)? as u64;
    let rec1 = be_u32(&head, 86).ok_or_else(bad)? as u64;
    let len = rec1.saturating_sub(rec0).min(1 << 20) as usize; // record 0 holds the headers
    let mut r0 = vec![0u8; len];
    f.seek(SeekFrom::Start(rec0))?;
    f.read_exact(&mut r0).map_err(|_| bad())?;
    parse_mobi_record0(&r0).ok_or_else(bad)
}

fn parse_mobi_record0(r0: &[u8]) -> Option<Meta> {
    let mut m = Meta::default();
    // PalmDOC header: encryption type at 12 (0 = none, 1 = old Mobipocket, 2 = Mobipocket DRM).
    m.drm = be_u16(r0, 12)? != 0;
    if r0.get(16..20)? != b"MOBI" {
        return Some(m);
    }
    let mobi_len = be_u32(r0, 20)? as usize;
    let utf8 = be_u32(r0, 28)? == 65001;
    let decode = |b: &[u8]| -> Option<String> {
        let s = if utf8 { String::from_utf8_lossy(b).into_owned() } else { b.iter().map(|&c| c as char).collect() };
        clean(&s)
    };
    let name_off = be_u32(r0, 84)? as usize;
    let name_len = be_u32(r0, 88)? as usize;
    m.title = r0.get(name_off..name_off + name_len).and_then(decode);
    let exth_flag = be_u32(r0, 128).unwrap_or(0);
    let exth = 16 + mobi_len;
    if exth_flag & 0x40 != 0 && r0.get(exth..exth + 4) == Some(b"EXTH") {
        let count = be_u32(r0, exth + 8)? as usize;
        let mut at = exth + 12;
        for _ in 0..count {
            let typ = be_u32(r0, at)?;
            let rlen = be_u32(r0, at + 4)? as usize;
            if rlen < 8 {
                break;
            }
            let data = r0.get(at + 8..at + rlen)?;
            match typ {
                100 => {
                    if let Some(a) = decode(data) {
                        push_unique(&mut m.authors, a);
                    }
                }
                101 => m.publisher = decode(data),
                103 => m.description = decode(data).map(|d| strip_tags(&d)),
                105 => {
                    if let Some(s) = decode(data) {
                        push_unique(&mut m.subjects, s);
                    }
                }
                106 => m.published = decode(data),
                503 => m.title = decode(data).or(m.title.take()),
                524 => m.language = decode(data).map(|l| l.to_lowercase()),
                _ => {}
            }
            at += rlen;
        }
    }
    Some(m)
}

// ---------------- Audio ----------------

fn read_audio(path: &Path) -> Result<Meta> {
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::{Accessor, ItemKey};

    let tagged = lofty::read_from_path(path).map_err(|e| Error::msg(format!("can't read audio: {e}")))?;
    let mut m = Meta { duration_secs: Some(tagged.properties().duration().as_secs() as i64), ..Default::default() };
    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        // Audiobooks usually put the book title in Album and the author in Artist
        // or Album Artist; Composer is the common place for the narrator.
        m.title = tag.album().and_then(|s| clean(&s)).or_else(|| tag.title().and_then(|s| clean(&s)));
        let author = tag
            .get_string(&ItemKey::AlbumArtist)
            .and_then(clean)
            .or_else(|| tag.artist().and_then(|s| clean(&s)));
        if let Some(a) = author {
            m.authors = split_people(&a);
        }
        if let Some(n) = tag.get_string(&ItemKey::Composer).and_then(clean) {
            m.narrators = split_people(&n);
        }
        if let Some(c) = tag.comment().and_then(|s| clean(&s)) {
            m.description = Some(c);
        }
        if let Some(y) = tag.year() {
            m.published = Some(y.to_string());
        }
        if let Some(g) = tag.genre().and_then(|s| clean(&s)) {
            if !g.eq_ignore_ascii_case("audiobook") {
                m.subjects.push(g);
            }
        }
    }
    Ok(m)
}

fn split_people(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    for p in s.split([';', '/', '&']).flat_map(|p| p.split(", ")) {
        if let Some(p) = clean(p) {
            push_unique(&mut v, p);
        }
    }
    v
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// Build a minimal EPUB for tests.
    pub fn make_epub(path: &Path, opf_metadata: &str, encryption: Option<&str>) {
        let f = File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opt = zip::write::SimpleFileOptions::default();
        z.start_file("META-INF/container.xml", opt).unwrap();
        z.write_all(br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).unwrap();
        z.start_file("OEBPS/content.opf", opt).unwrap();
        write!(
            z,
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf" version="2.0"><metadata>{opf_metadata}</metadata><manifest/></package>"#
        )
        .unwrap();
        if let Some(e) = encryption {
            z.start_file("META-INF/encryption.xml", opt).unwrap();
            z.write_all(e.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("noolagam-meta-{}-{name}", std::process::id()))
    }

    #[test]
    fn epub2_with_calibre_series() {
        let p = tmp("a.epub");
        make_epub(
            &p,
            r#"<dc:title>பொன்னியின் செல்வன் - புது வெள்ளம்</dc:title>
               <dc:creator opf:role="aut">Kalki Krishnamurthy</dc:creator>
               <dc:language>ta</dc:language>
               <dc:subject>Historical fiction</dc:subject>
               <dc:description>&lt;p&gt;Part &lt;b&gt;one&lt;/b&gt;&lt;/p&gt;</dc:description>
               <meta name="calibre:series" content="Ponniyin Selvan"/>
               <meta name="calibre:series_index" content="1.0"/>"#,
            None,
        );
        let m = read(&p, "epub").unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(m.title.as_deref(), Some("பொன்னியின் செல்வன் - புது வெள்ளம்"));
        assert_eq!(m.authors, vec!["Kalki Krishnamurthy"]);
        assert_eq!(m.language.as_deref(), Some("ta"));
        assert_eq!(m.series.as_deref(), Some("Ponniyin Selvan"));
        assert_eq!(m.series_index, Some(1.0));
        assert_eq!(m.subjects, vec!["Historical fiction"]);
        assert_eq!(m.description.as_deref(), Some("Part one"));
        assert!(!m.drm);
    }

    #[test]
    fn epub3_collection_and_narrator() {
        let p = tmp("b.epub");
        make_epub(
            &p,
            r##"<dc:title>Moby-Dick</dc:title>
               <dc:creator id="c1">Herman Melville</dc:creator>
               <dc:creator id="c2">Some Reader</dc:creator>
               <meta refines="#c2" property="role">nrt</meta>
               <meta property="belongs-to-collection" id="s">Great Novels</meta>
               <meta refines="#s" property="group-position">7</meta>"##,
            None,
        );
        let m = read(&p, "epub").unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(m.authors, vec!["Herman Melville"]);
        assert_eq!(m.narrators, vec!["Some Reader"]);
        assert_eq!(m.series.as_deref(), Some("Great Novels"));
        assert_eq!(m.series_index, Some(7.0));
    }

    #[test]
    fn epub_drm_vs_font_obfuscation() {
        let font = r#"<encryption><EncryptedData><EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/></EncryptedData></encryption>"#;
        let adept = r#"<encryption><EncryptedData><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></EncryptedData></encryption>"#;
        let p = tmp("c.epub");
        make_epub(&p, "<dc:title>x</dc:title>", Some(font));
        assert!(!read(&p, "epub").unwrap().drm);
        make_epub(&p, "<dc:title>x</dc:title>", Some(adept));
        assert!(read(&p, "epub").unwrap().drm);
        std::fs::remove_file(&p).ok();
    }

    /// Minimal MOBI record 0 with EXTH author/title/language.
    fn mobi_record0(encryption: u16) -> Vec<u8> {
        let mut r = vec![0u8; 16 + 232];
        r[12..14].copy_from_slice(&encryption.to_be_bytes());
        r[16..20].copy_from_slice(b"MOBI");
        r[20..24].copy_from_slice(&232u32.to_be_bytes());
        r[28..32].copy_from_slice(&65001u32.to_be_bytes());
        r[128..132].copy_from_slice(&0x40u32.to_be_bytes());
        let recs: [(u32, &str); 3] = [(100, "Jane Austen"), (503, "Pride and Prejudice"), (524, "en")];
        let mut exth = Vec::new();
        for (t, d) in recs {
            exth.extend_from_slice(&t.to_be_bytes());
            exth.extend_from_slice(&((d.len() + 8) as u32).to_be_bytes());
            exth.extend_from_slice(d.as_bytes());
        }
        r.extend_from_slice(b"EXTH");
        r.extend_from_slice(&((exth.len() + 12) as u32).to_be_bytes());
        r.extend_from_slice(&(recs.len() as u32).to_be_bytes());
        r.extend_from_slice(&exth);
        let name = b"Pride_and_Prej";
        let off = r.len() as u32;
        r[84..88].copy_from_slice(&off.to_be_bytes());
        r[88..92].copy_from_slice(&(name.len() as u32).to_be_bytes());
        r.extend_from_slice(name);
        r
    }

    #[test]
    fn mobi_exth_and_drm() {
        let m = parse_mobi_record0(&mobi_record0(0)).unwrap();
        assert_eq!(m.title.as_deref(), Some("Pride and Prejudice"));
        assert_eq!(m.authors, vec!["Jane Austen"]);
        assert_eq!(m.language.as_deref(), Some("en"));
        assert!(!m.drm);
        assert!(parse_mobi_record0(&mobi_record0(2)).unwrap().drm);
    }

    #[test]
    fn mobi_file_roundtrip() {
        let r0 = mobi_record0(0);
        let mut f = vec![0u8; 78 + 16];
        f[60..68].copy_from_slice(b"BOOKMOBI");
        f[76..78].copy_from_slice(&2u16.to_be_bytes());
        let start = (78 + 16) as u32;
        f[78..82].copy_from_slice(&start.to_be_bytes());
        f[86..90].copy_from_slice(&(start + r0.len() as u32).to_be_bytes());
        f.extend_from_slice(&r0);
        f.extend_from_slice(b"text record");
        let p = tmp("d.azw3");
        std::fs::write(&p, &f).unwrap();
        let m = read(&p, "azw3").unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(m.authors, vec!["Jane Austen"]);
        assert!(read(Path::new("Cargo.toml"), "azw3").is_err());
    }
}
