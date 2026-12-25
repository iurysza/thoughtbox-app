//! The document windows the control socket answers for, and the request handler.
//!
//! This is the Rust side of the original `AppDelegate.handleControlRequest` plus the page's
//! `cli.*` answers. Text stays inside `editor::Editor`; this module only reads it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use editor::Editor;
use serde_json::{Map, Value, json};

use super::doc::{self, Block};
use super::review::{self, Failure, Kind, ReviewItem, Status};
use super::server::RpcError;

/// The page's UI flags reported by `doc.read`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiFlags {
    pub read: bool,
    pub alternates: bool,
    pub panel: bool,
    pub overflow: bool,
    pub review: bool,
    pub lab: bool,
    pub source: bool,
    pub vim: bool,
}

impl UiFlags {
    fn to_json(self) -> Value {
        json!({
            "read": self.read,
            "alternates": self.alternates,
            "panel": self.panel,
            "overflow": self.overflow,
            "review": self.review,
            "lab": self.lab,
            "source": self.source,
            "vim": self.vim,
        })
    }

    /// Opening the Review sidebar leaves read mode and closes the overflow panel.
    fn reveal_review(&mut self) {
        self.review = true;
        self.read = false;
        self.overflow = false;
    }
}

/// One document window. `reviews` is the list the CLI and the app read and change; `sync`
/// keeps it and the editor's own copy (which the saved file holds) the same, and remaps its
/// anchors when the editor's text changed since they were last placed.
pub struct Window {
    pub id: String,
    pub path: Option<PathBuf>,
    pub editor: Editor,
    pub reviews: Vec<ReviewItem>,
    pub ui: UiFlags,
    pub active_id: Option<String>,
    /// Block texts `reviews` are anchored to.
    seen: Vec<String>,
    /// `(doc_id, text_rev)` corresponding to `seen`.
    seen_key: Option<(u64, u64)>,
    /// Last `(doc_id, content_rev)` synced from the live app editor.
    synced_key: Option<(u64, u64)>,
}

impl Window {
    /// A window on `editor`, starting with the reviews its file holds.
    pub fn new(id: String, path: Option<PathBuf>, editor: Editor) -> Self {
        let reviews = editor.reviews().to_vec();
        let (seen, seen_key) = if reviews.is_empty() {
            (Vec::new(), None)
        } else {
            (
                editor::review::block_texts(editor.blocks()),
                Some((editor.doc_id(), editor.text_rev())),
            )
        };
        let synced_key = Some((editor.doc_id(), editor.content_rev()));
        Self {
            id,
            path,
            reviews,
            seen,
            seen_key,
            synced_key,
            editor,
            ui: UiFlags::default(),
            active_id: None,
        }
    }

    /// Replaces the editor (the app's copy after an edit) and syncs reviews with it.
    pub fn set_editor(&mut self, editor: Editor) {
        self.synced_key = Some((editor.doc_id(), editor.content_rev()));
        self.editor = editor;
        self.sync();
    }

    /// Syncs from the live app editor without cloning its undo history, skipping block
    /// clones and review remapping when the document content revision has not changed
    /// (e.g. pure caret/selection moves or UI flag toggles).
    pub fn sync_from_editor(&mut self, source: &Editor) {
        let key = (source.doc_id(), source.content_rev());
        if self.synced_key == Some(key) {
            self.editor.sync_selection_and_mode_from(source);
            return;
        }
        self.editor.mirror_from(source);
        self.synced_key = Some(key);
        self.sync();
    }

    fn ensure_seen(&mut self) {
        let text_key = (self.editor.doc_id(), self.editor.text_rev());
        if self.seen_key != Some(text_key) {
            self.seen = editor::review::block_texts(self.editor.blocks());
            self.seen_key = Some(text_key);
        }
    }

    /// Brings `reviews` up to date with the editor's text and hands them to the editor, so
    /// `editor.encode()` saves them. Anchors follow the edit: the editor's own remapped anchor
    /// is used when it has the item (it saw each step), else the text before and after are
    /// compared. Status, body and the list itself always come from `reviews`.
    pub fn sync(&mut self) {
        if self.reviews.is_empty() {
            self.seen.clear();
            self.seen_key = None;
            if !self.editor.reviews().is_empty() {
                self.editor.set_reviews(Vec::new());
            }
            return;
        }
        let text_key = (self.editor.doc_id(), self.editor.text_rev());
        if self.seen_key != Some(text_key) {
            self.follow_text();
            self.seen_key = Some(text_key);
        }
        if self.editor.reviews() != self.reviews.as_slice() {
            self.editor.set_reviews(self.reviews.clone());
        }
    }

    /// Moves the review anchors from the `seen` texts to the editor's text.
    fn follow_text(&mut self) {
        let blocks = self.editor.blocks();
        let same = |seen: &String, block: &editor::Block| {
            let mut rest = seen.as_str();
            block.runs.iter().all(|run| {
                rest.strip_prefix(run.text.as_str())
                    .map(|r| rest = r)
                    .is_some()
            }) && rest.is_empty()
        };
        if self.seen.len() == blocks.len() && self.seen.iter().zip(blocks).all(|(s, b)| same(s, b))
        {
            return;
        }
        let stepped: HashMap<&str, &ReviewItem> = self
            .editor
            .reviews()
            .iter()
            .filter(|e| e.anchor.is_some())
            .map(|e| (e.id.as_str(), e))
            .collect();
        // The whole-document remap is only for anchors the editor did not step itself.
        if self
            .reviews
            .iter()
            .any(|item| item.anchor.is_some() && !stepped.contains_key(item.id.as_str()))
        {
            let now = editor::review::block_texts(blocks);
            self.reviews = review::remap_reviews(&self.reviews, &self.seen, &now);
        }
        for item in &mut self.reviews {
            if let Some(own) = stepped.get(item.id.as_str()) {
                item.anchor.clone_from(&own.anchor);
            }
        }
        self.seen.truncate(blocks.len());
        for (seen, block) in self.seen.iter_mut().zip(blocks) {
            if !same(seen, block) {
                *seen = block.text();
            }
        }
        let known = self.seen.len();
        self.seen
            .extend(blocks[known..].iter().map(editor::Block::text));
    }

    pub fn blocks(&self) -> Vec<Block> {
        doc::blocks(&self.editor)
    }

    /// File name, else the first heading, else "Untitled", as the original `displayTitle`.
    pub fn title(&self) -> String {
        if let Some(name) = self.path.as_deref().and_then(Path::file_name) {
            return name.to_string_lossy().into_owned();
        }
        self.title_from_blocks(&self.blocks())
    }

    fn title_from_blocks(&self, blocks: &[Block]) -> String {
        if let Some(name) = self.path.as_deref().and_then(Path::file_name) {
            return name.to_string_lossy().into_owned();
        }
        blocks
            .iter()
            .find(|b| matches!(b.kind, editor::BlockKind::H(_)) && !b.text.trim().is_empty())
            .map_or_else(|| "Untitled".to_string(), |b| b.text.trim().to_string())
    }

    fn path_json(&self) -> Value {
        self.path
            .as_ref()
            .map_or(Value::Null, |p| json!(p.to_string_lossy()))
    }

    fn open_count(&self) -> usize {
        review::counts(&self.reviews).open
    }

    fn info(&self, front: bool) -> Value {
        let blocks = self.blocks();
        let stats = doc::stats(&blocks);
        json!({
            "id": self.id,
            "title": self.title_from_blocks(&blocks),
            "path": self.path_json(),
            "front": front,
            "words": stats.words,
            "chars": stats.chars,
            "reviewCount": self.open_count(),
        })
    }

    fn selection_json(&self, blocks: &[Block]) -> Value {
        let range = self.editor.selection();
        let (Some(start), Some(end)) = (
            doc::position_of(blocks, range.start),
            doc::position_of(blocks, range.end),
        ) else {
            return Value::Null;
        };
        json!({
            "start": { "block": start.0, "offset": start.1 },
            "end": { "block": end.0, "offset": end.1 },
            "collapsed": range.start == range.end,
            "backward": false,
        })
    }

    fn read(&self) -> Map<String, Value> {
        let blocks = self.blocks();
        let stats = doc::stats(&blocks);
        let mut out = Map::new();
        out.insert("text".into(), json!(doc::serialize(&self.editor, false)));
        out.insert("markdown".into(), json!(doc::serialize(&self.editor, true)));
        out.insert(
            "blocks".into(),
            Value::Array(
                blocks
                    .iter()
                    .enumerate()
                    .map(|(i, b)| doc::block_json(i, b))
                    .collect(),
            ),
        );
        out.insert("selection".into(), self.selection_json(&blocks));
        out.insert("ui".into(), self.ui.to_json());
        out.insert(
            "counts".into(),
            json!({ "words": stats.words, "chars": stats.chars }),
        );
        out.insert("reviewCount".into(), json!(self.open_count()));
        out.insert("title".into(), json!(self.title_from_blocks(&blocks)));
        out.insert("path".into(), self.path_json());
        out
    }

    fn find(&self, id: &str) -> Result<&ReviewItem, Failure> {
        self.reviews
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| not_found(id))
    }

    /// The open item after `removed` in sidebar order, for the next active item.
    fn next_open_after(&self, removed: &str) -> Option<String> {
        let open = review::partition(&self.reviews, true);
        let index = open.iter().position(|item| item.id == removed).unwrap_or(0);
        let remaining: Vec<_> = open.into_iter().filter(|item| item.id != removed).collect();
        if remaining.is_empty() {
            return None;
        }
        Some(remaining[index.min(remaining.len() - 1)].id.clone())
    }
}

fn not_found(id: &str) -> Failure {
    Failure {
        code: "not_found",
        message: format!("Review item \"{id}\" was not found."),
        details: Map::new(),
    }
}

fn missing_id(action: &str) -> Failure {
    Failure {
        code: "missing_id",
        message: format!("Provide a review ID to {action}."),
        details: Map::new(),
    }
}

impl From<Failure> for RpcError {
    fn from(f: Failure) -> Self {
        RpcError {
            code: f.code.to_string(),
            message: f.message,
            details: f.details,
        }
    }
}

/// Source of review ids and timestamps, injected so tests can pin them.
pub trait Entropy: Send {
    fn review_id(&mut self) -> String;
    fn now_ms(&mut self) -> u64;
}

/// Wall clock and a splitmix64 generator seeded from it and the process id.
pub struct SystemEntropy {
    state: u64,
}

impl Default for SystemEntropy {
    fn default() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Self {
            state: nanos ^ (u64::from(std::process::id()) << 32) | 1,
        }
    }
}

impl Entropy for SystemEntropy {
    /// `r` and six base-36 characters, as the original `newReviewId`.
    fn review_id(&mut self) -> String {
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let mut id = String::from("r");
        for _ in 0..6 {
            id.push(DIGITS[(z % 36) as usize] as char);
            z /= 36;
        }
        id
    }

    fn now_ms(&mut self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }
}

pub struct Workspace {
    windows: Vec<Window>,
    /// Ids from front to back. The first is the frontmost window.
    order: Vec<String>,
    next_window: usize,
    entropy: Box<dyn Entropy>,
}

impl Workspace {
    pub fn new(entropy: Box<dyn Entropy>) -> Self {
        Self {
            windows: Vec::new(),
            order: Vec::new(),
            next_window: 1,
            entropy,
        }
    }

    /// Opens a window in front and returns its id (`w1`, `w2`, ...).
    pub fn open(&mut self, path: Option<PathBuf>, editor: Editor) -> String {
        let id = format!("w{}", self.next_window);
        self.next_window += 1;
        self.windows.push(Window::new(id.clone(), path, editor));
        self.order.insert(0, id.clone());
        id
    }

    pub fn bring_to_front(&mut self, id: &str) -> bool {
        let Some(at) = self.order.iter().position(|w| w == id) else {
            return false;
        };
        let id = self.order.remove(at);
        self.order.insert(0, id);
        true
    }

    pub fn close(&mut self, id: &str) -> bool {
        let before = self.windows.len();
        self.windows.retain(|w| w.id != id);
        self.order.retain(|w| w != id);
        self.windows.len() != before
    }

    pub fn window(&self, id: &str) -> Option<&Window> {
        self.windows.iter().find(|w| w.id == id)
    }

    pub fn window_mut(&mut self, id: &str) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub fn front(&self) -> Option<&str> {
        self.order.first().map(String::as_str)
    }

    /// A review id no open window uses yet.
    fn fresh_review_id(&mut self) -> String {
        loop {
            let id = self.entropy.review_id();
            let taken = self
                .windows
                .iter()
                .any(|w| w.reviews.iter().any(|item| item.id == id));
            if !taken {
                return id;
            }
        }
    }

    fn target(&self, params: &Map<String, Value>) -> Result<String, RpcError> {
        match params.get("window").and_then(Value::as_str).filter(|w| !w.is_empty()) {
            Some(requested) => self.window(requested).map(|w| w.id.clone()).ok_or_else(|| {
                RpcError::new(
                    "unknown_window",
                    format!("No open window with id \"{requested}\". Run `thoughtbox windows` to list open windows."),
                )
            }),
            None => self
                .front()
                .map(str::to_string)
                .ok_or_else(|| RpcError::new("no_window", "No document window is open in Thoughtbox.")),
        }
    }

    /// Answers one allowed control method. Never edits document text.
    pub fn handle(
        &mut self,
        method: &str,
        params: &Map<String, Value>,
    ) -> Result<Map<String, Value>, RpcError> {
        for window in &mut self.windows {
            window.sync();
        }
        if method == "windows" {
            let front = self.front().map(str::to_string);
            let list: Vec<Value> = self
                .windows
                .iter()
                .map(|w| w.info(front.as_deref() == Some(w.id.as_str())))
                .collect();
            let mut out = Map::new();
            out.insert("windows".into(), Value::Array(list));
            return Ok(out);
        }

        let id = self.target(params)?;
        let answer = self.answer(&id, method, params);
        if let Some(window) = self.window_mut(&id) {
            window.sync();
        }
        let mut out = answer?;
        out.insert("window".into(), json!(id));
        Ok(out)
    }

    fn answer(
        &mut self,
        id: &str,
        method: &str,
        params: &Map<String, Value>,
    ) -> Result<Map<String, Value>, RpcError> {
        let review_id = |params: &Map<String, Value>| -> Option<String> {
            let value = params.get("id")?;
            if !review::truthy(value) {
                return None;
            }
            Some(
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_string),
            )
        };

        match method {
            "doc.read" => Ok(self.window(id).expect("target exists").read()),
            "review.list" => {
                let window = self.window(id).expect("target exists");
                let open_only = params.get("status").and_then(Value::as_str) == Some("open");
                let reviews: Vec<Value> = review::partition(&window.reviews, open_only)
                    .iter()
                    .map(|item| review::item_json(item))
                    .collect();
                Ok(object(json!({
                    "reviews": reviews,
                    "counts": review::counts(&window.reviews).to_json(),
                    "open": window.ui.review,
                    "activeId": window.active_id,
                })))
            }
            "review.comment" | "review.suggest" => {
                let suggest = method == "review.suggest";
                let mut spec = params.clone();
                let default_kind = if suggest {
                    spec.insert("kind".into(), json!("suggestion"));
                    Kind::Suggestion
                } else if params.get("general").is_some_and(review::truthy) {
                    Kind::General
                } else {
                    Kind::Comment
                };
                let review_id = self.fresh_review_id();
                let now = self.entropy.now_ms();
                let window = self.window_mut(id).expect("target exists");
                window.ensure_seen();
                let item =
                    review::build_item(&window.blocks(), &spec, default_kind, review_id, now)?;
                window.active_id = Some(item.id.clone());
                window.reviews.push(item.clone());
                window.ui.reveal_review();
                Ok(object(
                    json!({ "ok": true, "review": review::item_json(&item) }),
                ))
            }
            "review.batch" => self.batch(id, params),
            "review.focus" => {
                let Some(target) = review_id(params) else {
                    return Err(missing_id("focus").into());
                };
                let window = self.window_mut(id).expect("target exists");
                let item = window.find(&target)?.clone();
                window.active_id = Some(item.id.clone());
                window.ui.reveal_review();
                Ok(object(
                    json!({ "ok": true, "review": review::item_json(&item) }),
                ))
            }
            "review.resolve" => {
                let Some(target) = review_id(params) else {
                    return Err(missing_id("resolve").into());
                };
                let window = self.window_mut(id).expect("target exists");
                window.find(&target)?;
                let next = if window.active_id.as_deref() == Some(target.as_str()) {
                    window.next_open_after(&target)
                } else {
                    window.active_id.clone()
                };
                for item in &mut window.reviews {
                    if item.id == target {
                        item.status = Status::Resolved;
                    }
                }
                window.active_id = next;
                Ok(object(
                    json!({ "ok": true, "id": target, "status": "resolved" }),
                ))
            }
            "review.delete" => {
                let Some(target) = review_id(params) else {
                    return Err(missing_id("delete").into());
                };
                let window = self.window_mut(id).expect("target exists");
                window.find(&target)?;
                let next = if window.active_id.as_deref() == Some(target.as_str()) {
                    window.next_open_after(&target)
                } else {
                    window.active_id.clone()
                };
                window.reviews.retain(|item| item.id != target);
                window.active_id = next;
                Ok(object(json!({ "ok": true, "id": target, "deleted": true })))
            }
            "review.clear" => {
                let resolved_only = params.get("resolvedOnly").is_some_and(review::truthy);
                let window = self.window_mut(id).expect("target exists");
                let before = window.reviews.len();
                if resolved_only {
                    window.reviews.retain(|item| item.status == Status::Open);
                } else {
                    window.reviews.clear();
                }
                let removed = before - window.reviews.len();
                if let Some(active) = &window.active_id
                    && !window.reviews.iter().any(|item| &item.id == active)
                {
                    window.active_id = None;
                }
                Ok(object(
                    json!({ "ok": true, "removed": removed, "remaining": window.reviews.len() }),
                ))
            }
            "review.open" => {
                self.window_mut(id)
                    .expect("target exists")
                    .ui
                    .reveal_review();
                Ok(object(json!({ "ok": true, "open": true })))
            }
            "review.close" => {
                self.window_mut(id).expect("target exists").ui.review = false;
                Ok(object(json!({ "ok": true, "open": false })))
            }
            other => Err(RpcError::new(
                "unknown_method",
                format!(
                    "Method \"{other}\" is not supported. Thoughtbox's CLI only allows read and review operations."
                ),
            )),
        }
    }

    fn batch(
        &mut self,
        id: &str,
        params: &Map<String, Value>,
    ) -> Result<Map<String, Value>, RpcError> {
        let empty = || Failure {
            code: "empty_batch",
            message: "Batch expects a non-empty JSON array of review items.".into(),
            details: Map::new(),
        };
        let Some(items) = params
            .get("items")
            .and_then(Value::as_array)
            .filter(|items| !items.is_empty())
        else {
            return Err(empty().into());
        };
        let blocks = self.window(id).expect("target exists").blocks();
        let base = self.entropy.now_ms();
        let mut created = Vec::with_capacity(items.len());
        for (index, spec) in items.iter().enumerate() {
            let Some(spec) = spec.as_object() else {
                let mut details = Map::new();
                details.insert("index".into(), json!(index));
                return Err(RpcError {
                    code: "invalid_item".into(),
                    message: format!("Batch item {index} must be an object."),
                    details,
                });
            };
            let mut spec = spec.clone();
            if spec.get("kind").is_none_or(Value::is_null) {
                let inferred = if spec.contains_key("replace") {
                    "suggestion"
                } else if spec.get("general").is_some_and(review::truthy) {
                    "general"
                } else {
                    "comment"
                };
                spec.insert("kind".into(), json!(inferred));
            }
            let mut review_id = self.fresh_review_id();
            while created.iter().any(|item: &ReviewItem| item.id == review_id) {
                review_id = self.fresh_review_id();
            }
            match review::build_item(
                &blocks,
                &spec,
                Kind::Comment,
                review_id,
                base + index as u64,
            ) {
                Ok(item) => created.push(item),
                Err(mut failure) => {
                    failure.message = format!("Batch item {index}: {}", failure.message);
                    failure.details.insert("index".into(), json!(index));
                    return Err(failure.into());
                }
            }
        }
        let window = self.window_mut(id).expect("target exists");
        window.ensure_seen();
        window.active_id = Some(created[0].id.clone());
        window.reviews.extend(created.iter().cloned());
        window.ui.reveal_review();
        let reviews: Vec<Value> = created.iter().map(review::item_json).collect();
        Ok(object(
            json!({ "ok": true, "reviews": reviews, "count": created.len() }),
        ))
    }
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(u64);

    impl Entropy for Fixed {
        fn review_id(&mut self) -> String {
            self.0 += 1;
            format!("r{}", self.0)
        }
        fn now_ms(&mut self) -> u64 {
            1_000
        }
    }

    const DOC: &str = "# Draft\n\nThis clear opening feels very good.\n\nThe end.";

    fn params(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    fn workspace(file: &str) -> (Workspace, String) {
        let mut ws = Workspace::new(Box::new(Fixed(0)));
        let id = ws.open(None, Editor::decode(file));
        (ws, id)
    }

    fn first_anchor(ws: &mut Workspace) -> Value {
        let listed = ws.handle("review.list", &Map::new()).unwrap();
        listed["reviews"][0]["anchor"].clone()
    }

    #[test]
    fn reviews_in_the_file_are_listed() {
        let mut e = Editor::decode(DOC);
        e.set_reviews(vec![ReviewItem {
            id: "r9".into(),
            kind: Kind::Comment,
            scope: review::Scope::Paragraph,
            body: "Open stronger.".into(),
            status: Status::Open,
            created_at: 5,
            author: None,
            suggestion: None,
            anchor: Some(review::Anchor::new(
                2,
                0,
                35,
                "This clear opening feels very good.",
            )),
        }]);
        let (mut ws, _) = workspace(&e.encode());
        let listed = ws.handle("review.list", &Map::new()).unwrap();
        assert_eq!(listed["reviews"][0]["id"], "r9");
        assert_eq!(listed["counts"]["open"], 1);
    }

    #[test]
    fn app_edits_remap_cli_reviews_and_the_file_saves_them() {
        let (mut ws, id) = workspace(DOC);
        ws.handle(
            "review.comment",
            &params(json!({ "quote": "very good", "body": "Vague." })),
        )
        .unwrap();
        assert_eq!(first_anchor(&mut ws)["block"], 2);

        // The app edits its own copy, which has never seen the CLI's review, and hands it
        // back the way `src/main.rs` does.
        let mut doc = ws.window(&id).unwrap().editor.clone();
        doc.set_reviews(Vec::new());
        doc.select(0..0);
        doc.paste("Intro\n\n");
        doc.select(doc.text().find("very").unwrap()..doc.text().find("very").unwrap());
        doc.insert("really ");
        ws.window_mut(&id).unwrap().editor = doc;

        let anchor = first_anchor(&mut ws);
        assert_eq!(anchor["block"], 4);
        assert_eq!(anchor["start"], 32);
        assert_eq!(anchor["quote"], "very good");
        assert!(anchor.get("detached").is_none());

        let saved = ws.window(&id).unwrap().editor.encode();
        assert!(saved.contains("\"reviews\":["), "{saved}");
        let back = Editor::decode(&saved);
        assert_eq!(back.reviews()[0].anchor.as_ref().unwrap().start, 32);
    }

    #[test]
    fn set_editor_uses_the_editors_stepwise_anchors() {
        let (mut ws, id) = workspace(DOC);
        ws.handle(
            "review.comment",
            &params(json!({ "quote": "The end.", "body": "Weak ending." })),
        )
        .unwrap();
        let window = ws.window_mut(&id).unwrap();
        let mut doc = window.editor.clone();
        assert_eq!(doc.reviews().len(), 1);
        let at = doc.text().find("The end.").unwrap();
        doc.select(at..at + "The end.".len());
        doc.insert("Gone");
        assert!(doc.reviews()[0].anchor.as_ref().unwrap().detached);
        doc.undo();
        window.set_editor(doc);
        let anchor = window.reviews[0].anchor.clone().unwrap();
        assert!(!anchor.detached);
        assert_eq!(anchor.block, 4);
        window.reviews[0].status = Status::Resolved;
        window.sync();
        assert_eq!(window.editor.reviews()[0].status, Status::Resolved);
    }
}
