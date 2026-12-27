//! Spreadsheet (xlsx/xls/ods) and PowerPoint (pptx) content extraction.

use std::io::Read;

use calamine::Reader;

pub type Sheets = Vec<(String, Vec<Vec<String>>)>;

const MAX_ROWS: usize = 2000;

pub fn read_sheets(path: &str) -> Result<Sheets, String> {
    let mut book = calamine::open_workbook_auto(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).map_err(|e| e.to_string())?;
        let rows = range
            .rows()
            .take(MAX_ROWS)
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect();
        out.push((name, rows));
    }
    Ok(out)
}

/// Text of every slide of a .pptx, in slide order.
pub fn pptx_text(path: &str) -> Result<String, String> {
    let mut zip = fbcore::archives::open_zip(path).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for n in 1.. {
        let Ok(mut file) = zip.by_name(&format!("ppt/slides/slide{n}.xml")) else {
            break;
        };
        let mut xml = String::new();
        file.read_to_string(&mut xml).map_err(|e| e.to_string())?;
        out.push_str(&format!("# Slide {n}\n\n{}\n\n", slide_text(&xml)));
    }
    if out.is_empty() {
        return Err("No slides found".into());
    }
    Ok(out)
}

fn slide_text(xml: &str) -> String {
    let re = regex::Regex::new(r"(?s)<a:t>(.*?)</a:t>|</a:p>").expect("valid regex");
    let mut text = String::new();
    for cap in re.captures_iter(xml) {
        match cap.get(1) {
            Some(t) => text.push_str(t.as_str()),
            None if !text.ends_with('\n') => text.push('\n'),
            None => {}
        }
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_text_keeps_paragraphs_and_entities() {
        let xml = "<a:p><a:r><a:t>Tom &amp; </a:t></a:r><a:r><a:t>Jerry</a:t></a:r></a:p><a:p><a:t>Two</a:t></a:p>";
        assert_eq!(slide_text(xml), "Tom & Jerry\nTwo");
    }
}
