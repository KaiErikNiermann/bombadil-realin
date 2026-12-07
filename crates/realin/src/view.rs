//! `realin view`: a page for looking through a run, action by action.
//!
//! The page lists Bombadil's actions; for the one selected it shows the screenshot Bombadil
//! picked it on (or the one it led to), with the pointer path, presses and releases it sent drawn
//! over it, a timeline of the run's waits and a table of its input events. It is one HTML file,
//! with the data in it, next to a folder of the screenshots from `trace.bin`, so it opens from
//! disk with no server and changes nothing in the run folder outside its own folder.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::events::{self, Action, Attribution, Event};

const TEMPLATE: &str = include_str!("view/index.html");
const STYLES: [&str; 3] = [
    include_str!("view/tokens.css"),
    include_str!("view/vendor/zoompan.css"),
    include_str!("view/view.css"),
];
const SCRIPTS: [&str; 2] = [
    include_str!("view/vendor/zoompan.classic.js"),
    include_str!("view/view.js"),
];
/// The page's cascade layers, first to last; declared before any stylesheet so the order holds
/// whichever declares a layer first.
const LAYERS: &str = "@layer tokens, base, layout, components;";
/// The screen size assumed when the run has no screenshot to measure: realin's default.
const DEFAULT_SIZE: (usize, usize) = (1024, 768);
/// Folder of the screenshots, next to the page.
const STATES_DIR: &str = "states";

/// What [`write`] wrote.
#[derive(Debug, Clone)]
pub struct Written {
    /// The page.
    pub page: PathBuf,
    /// How many screenshots it shows.
    pub screenshots: usize,
    pub attribution: Attribution,
}

/// The data the page's script reads.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageData<'a> {
    name: String,
    input: Option<String>,
    exit_code: Option<i64>,
    attribution: Attribution,
    actions: &'a [Action],
    events: &'a [Event],
    /// Per trace state, its screenshot's path relative to the page.
    states: Vec<Option<String>>,
    /// The screenshots' size in pixels, which is the page's size in CSS pixels at Chrome's
    /// default scale of 1 that realin runs with.
    width: usize,
    height: usize,
}

/// The parts of `run.json` the page shows.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunFile {
    input: Option<String>,
    exit_code: Option<i64>,
}

#[derive(Deserialize)]
struct StateMeta {
    #[serde(default)]
    state: Screenshot,
}

#[derive(Default, Deserialize)]
struct Screenshot {
    screenshot: Option<String>,
}

/// Write the page for `run_dir` into `out`: `index.html` and a `states` folder.
///
/// # Errors
///
/// The run folder cannot be read (see [`events::load`]), or `out` cannot be written.
pub fn write(run_dir: &Path, out: &Path) -> Result<Written> {
    let run = events::load(run_dir)?;
    let states_dir = out.join(STATES_DIR);
    std::fs::create_dir_all(&states_dir)
        .with_context(|| format!("cannot create {}", states_dir.display()))?;
    let Screenshots { states, size } = write_screenshots(&run_dir.join("trace.bin"), &states_dir)?;
    let run_file: RunFile = std::fs::read(run_dir.join("run.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let (width, height) = size.unwrap_or(DEFAULT_SIZE);
    let data = PageData {
        name: run_dir
            .file_name()
            .map_or_else(|| "run".to_owned(), |n| n.to_string_lossy().into_owned()),
        input: run_file.input,
        exit_code: run_file.exit_code,
        attribution: run.attribution,
        actions: &run.actions,
        events: &run.events,
        states,
        width,
        height,
    };
    let page = out.join("index.html");
    std::fs::write(&page, render(&data)?)
        .with_context(|| format!("cannot write {}", page.display()))?;
    Ok(Written {
        page,
        screenshots: data.states.iter().flatten().count(),
        attribution: run.attribution,
    })
}

/// The screenshots written for a page.
struct Screenshots {
    /// Per trace state, its screenshot's path relative to the page.
    states: Vec<Option<String>>,
    /// The first screenshot's width and height.
    size: Option<(usize, usize)>,
}

/// Write each trace state's screenshot into `dir`. A run without a trace has none.
fn write_screenshots(trace: &Path, dir: &Path) -> Result<Screenshots> {
    let mut states = Vec::new();
    let mut size = None;
    if !trace.exists() {
        return Ok(Screenshots { states, size });
    }
    let reader = match bombadil_trace::open_trace::<StateMeta>(trace) {
        Ok(reader) => reader,
        Err(err) => {
            tracing::warn!("cannot read {}: {err:#}", trace.display());
            return Ok(Screenshots { states, size });
        }
    };
    for state in reader {
        let state = match state {
            Ok(state) => state,
            Err(err) => {
                tracing::warn!("{} ends early: {err:#}", trace.display());
                break;
            }
        };
        let Some(bytes) = state.payload else {
            states.push(None);
            continue;
        };
        let extension = match state.metadata.state.screenshot.as_deref() {
            Some("jpeg" | "jpg") => "jpg",
            Some("png") => "png",
            Some("webp") => "webp",
            _ => "bin",
        };
        if size.is_none() {
            size = imagesize::blob_size(&bytes)
                .ok()
                .map(|s| (s.width, s.height));
        }
        let name = format!("{:05}.{extension}", state.index);
        let path = dir.join(&name);
        std::fs::write(&path, &bytes)
            .with_context(|| format!("cannot write {}", path.display()))?;
        states.push(Some(format!("{STATES_DIR}/{name}")));
    }
    Ok(Screenshots { states, size })
}

/// The page, with the styles, scripts and data put into the template.
fn render(data: &PageData<'_>) -> Result<String> {
    // `<` only occurs inside JSON strings, where `<` means the same; without it a `</script>`
    // in an action's text or a URL would end the data early.
    let json = serde_json::to_string(data)?.replace('<', "\\u003c");
    let styles = std::iter::once(LAYERS)
        .chain(STYLES)
        .collect::<Vec<_>>()
        .join("\n");
    let mut page = TEMPLATE.to_owned();
    for (marker, value) in [
        ("realin-title", escape_html(&data.name)),
        ("/* realin:styles */", styles),
        ("realin-data", json),
        ("/* realin:scripts */", SCRIPTS.join("\n")),
    ] {
        ensure!(
            page.matches(marker).count() == 1,
            "the page template must hold {marker} once"
        );
        page = page.replacen(marker, &value, 1);
    }
    Ok(page)
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_with(text: &str) -> PageData<'static> {
        let actions: &'static [Action] = Box::leak(Box::new([Action {
            index: 0,
            at_s: 0.0,
            name: "Clicking".into(),
            text: text.into(),
            points: vec![[1.0, 2.0]],
            url: None,
            violations: Vec::new(),
            events: 0,
        }]));
        PageData {
            name: "a<b".into(),
            input: Some("x11".into()),
            exit_code: Some(0),
            attribution: Attribution::Marked,
            actions,
            events: &[],
            states: vec![Some("states/00000.jpg".into())],
            width: 1024,
            height: 768,
        }
    }

    /// The JSON the page's script reads.
    fn data_of(page: &str) -> serde_json::Value {
        let marker = "id=\"run-data\">";
        let start = page.find(marker).unwrap() + marker.len();
        let end = start + page[start..].find("</script>").unwrap();
        serde_json::from_str(&page[start..end]).unwrap()
    }

    #[test]
    fn page_text_cannot_end_the_data_or_a_script_early() {
        for asset in STYLES.iter().chain(&SCRIPTS) {
            let asset = asset.to_lowercase();
            assert!(
                !asset.contains("</script") && !asset.contains("</style"),
                "an inlined asset would end its element early"
            );
        }
        let page = render(&data_with("Clicking <a> </script><script>alert(1)")).unwrap();
        assert!(!page.contains("</script><script>alert"), "{page}");
        assert!(page.contains("<title>a&lt;b</title>"));
        assert_eq!(page.matches("</script>").count(), 3);
    }

    /// The first bytes of a PNG `width` by `height`, as far as a size reader looks.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    #[test]
    fn a_run_folder_becomes_a_page_with_its_screenshots() {
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path();
        std::fs::write(
            run.join("bombadil.log"),
            "00:00.000 Clicking <li> (x: 10.0, y: 20.0)\n00:00.050 Waiting\n",
        )
        .unwrap();
        std::fs::write(
            run.join("input.jsonl"),
            "{\"kind\":\"action\",\"t\":1.0,\"index\":0,\"line\":\"x\"}\n\
             {\"kind\":\"cdp\",\"t\":1.1,\"method\":\"Input.dispatchMouseEvent\",\"params\":{\"type\":\"mousePressed\",\"x\":10.0,\"y\":20.0}}\n\
             {\"kind\":\"action\",\"t\":1.2,\"index\":1,\"line\":\"x\"}\n",
        )
        .unwrap();
        let mut trace = bombadil_trace::TraceFileWriter::create(
            &run.join("trace.bin"),
            bombadil_trace::TraceDriver::Browser,
            false,
        )
        .unwrap();
        let state = |action: serde_json::Value| {
            serde_json::json!({
                "timestamp": 0, "action": action, "snapshots": [], "violations": [],
                "state": { "url": "http://page/", "screenshot": "png" },
            })
        };
        let click =
            serde_json::json!({"Click": {"fingerprint": {}, "point": {"x": 10.0, "y": 20.0}}});
        for action in [serde_json::Value::Null, click, serde_json::json!("Wait")] {
            trace
                .write_state(state(action), Some(Arc::new(png(640, 480))))
                .unwrap();
        }
        trace.finish().unwrap();

        let out = run.join("view");
        let written = write(run, &out).unwrap();
        assert_eq!(written.screenshots, 3);
        assert_eq!(written.attribution, Attribution::Marked);
        assert!(out.join("states/00002.png").is_file());
        let data = data_of(&std::fs::read_to_string(&written.page).unwrap());
        assert_eq!(
            (data["width"].as_u64(), data["height"].as_u64()),
            (Some(640), Some(480))
        );
        assert_eq!(data["actions"][0]["points"][0][0], 10.0);
        assert_eq!(data["actions"][0]["events"], 1);
        assert_eq!(data["actions"][0]["url"], "http://page/");
        assert_eq!(data["states"][1], "states/00001.png");
    }

    #[test]
    fn the_data_in_the_page_reads_back() {
        let data = data_of(&render(&data_with("Clicking <li>")).unwrap());
        assert_eq!(data["actions"][0]["text"], "Clicking <li>");
        assert_eq!(data["actions"][0]["points"][0][1], 2.0);
        assert_eq!(data["states"][0], "states/00000.jpg");
    }
}
