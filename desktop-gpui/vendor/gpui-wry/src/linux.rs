//! Offscreen Qt WebEngine transport. All callbacks are dispatched on GPUI's thread.
use futures::StreamExt;
use gpui::{
    App, Bounds, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Render, RenderImage, ScrollDelta, ScrollWheelEvent,
    Styled, Window, canvas, div, img,
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Mutex,
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
};

const MAX_FRAME: usize = 64 * 1024 * 1024;
const MAX_LINE: usize = 1024 * 1024;
const MAX_EVENTS: usize = 1024;
const FRAME_POOL_SLOTS: usize = 2;
/// Drop a pooled buffer instead of retaining it when the requested frame
/// shrinks drastically (more than 2x smaller above this floor).
const FRAME_POOL_SHRINK_FLOOR: usize = 256 * 1024;
#[derive(Clone, Debug)]
pub enum NativeEvent {
    Load { loading: bool, url: String },
    Location(String),
    Title(String),
    Error(String),
}
struct Frame {
    private: bool,
    bgra: bool,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}
/// Bounded 2-slot pixel buffer pool shared between the helper reader and GPUI
/// frame retirement. Buffers are only recycled when exclusively owned and never
/// for private overlays (auth / Bitwarden).
#[derive(Default)]
struct FramePool {
    buffers: Mutex<Vec<Vec<u8>>>,
}
impl FramePool {
    fn take(&self, len: usize) -> Vec<u8> {
        let reused = {
            let mut pool = self.buffers.lock().unwrap();
            let best = pool
                .iter()
                .enumerate()
                .filter(|(_, buf)| buf.capacity() >= len)
                .min_by_key(|(_, buf)| buf.capacity())
                .map(|(index, _)| index)
                .or_else(|| (!pool.is_empty()).then_some(0));
            best.map(|index| pool.swap_remove(index))
        };
        if let Some(mut buf) = reused {
            let shrink_limit = len.saturating_mul(2).max(FRAME_POOL_SHRINK_FLOOR);
            if buf.capacity() <= shrink_limit {
                if buf.len() > len {
                    buf.truncate(len);
                } else if buf.len() < len {
                    buf.resize(len, 0);
                }
                return buf;
            }
        }
        vec![0; len]
    }
    fn put(&self, buf: Vec<u8>) {
        if buf.capacity() == 0 || buf.capacity() > MAX_FRAME {
            return;
        }
        let mut pool = self.buffers.lock().unwrap();
        if pool.len() < FRAME_POOL_SLOTS {
            pool.push(buf);
        }
    }
    fn recycle_frame(&self, frame: Frame) {
        if !frame.private {
            self.put(frame.pixels);
        }
    }
    fn recycle_image(&self, private: bool, image: Arc<RenderImage>) {
        if private {
            return;
        }
        if let Ok(image) = Arc::try_unwrap(image) {
            if let Some(buf) = image.into_bytes(0) {
                self.put(buf);
            }
        }
    }
}
/// The one CPU copy a view retains. `private` lives beside the pixels it
/// describes, so the two can only be replaced together.
struct Rendered {
    private: bool,
    width: u32,
    height: u32,
    image: Arc<RenderImage>,
}
impl Rendered {
    fn new(mut frame: Frame) -> Option<Self> {
        if !frame.bgra {
            swap_red_blue(&mut frame.pixels);
        }
        let bgra = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)?;
        Some(Self {
            private: frame.private,
            width: frame.width,
            height: frame.height,
            image: Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])),
        })
    }
    /// Private pages are displayed but never handed out as pixels.
    fn snapshot(&self) -> Option<image::RgbaImage> {
        if self.private {
            return None;
        }
        let mut pixels = self.image.as_bytes(0)?.to_vec();
        swap_red_blue(&mut pixels);
        image::RgbaImage::from_raw(self.width, self.height, pixels)
    }
}
fn swap_red_blue(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}
#[derive(Default)]
struct Incoming {
    frames: HashMap<u64, Frame>,
    events: VecDeque<Value>,
    failure: Option<String>,
    wake: HashMap<u64, futures::channel::mpsc::Sender<()>>,
    input: Option<SyncSender<Vec<u8>>>,
    pool: Arc<FramePool>,
}
fn fail_locked(q: &mut Incoming, message: String) {
    if q.failure.is_none() {
        q.failure = Some(message);
    }
    // Dropping the sender closes the writer thread's channel and helper stdin
    // immediately so the helper exits cleanly without a polling monitor loop.
    q.input = None;
    for tx in q.wake.values_mut() {
        let _ = tx.try_send(());
    }
}
fn fail(incoming: &Arc<Mutex<Incoming>>, message: String) {
    let mut q = incoming.lock().unwrap();
    fail_locked(&mut q, message);
}
struct Process {
    incoming: Arc<Mutex<Incoming>>,
    pool: Arc<FramePool>,
    next_id: u64,
    profile: (PathBuf, PathBuf),
}
thread_local! { static PROCESS: RefCell<Option<Rc<RefCell<Process>>>> = const { RefCell::new(None) }; }
fn send(p: &Rc<RefCell<Process>>, value: Value) -> anyhow::Result<()> {
    let mut bytes = serde_json::to_vec(&value)?;
    if bytes.len() > MAX_LINE {
        anyhow::bail!("browser command exceeds size limit");
    }
    bytes.push(b'\n');
    let p = p.borrow();
    let mut q = p.incoming.lock().unwrap();
    if let Some(error) = q.failure.clone() {
        anyhow::bail!("browser helper: {error}");
    }
    let result = match q.input.as_ref() {
        Some(tx) => tx.try_send(bytes),
        None => Err(TrySendError::Disconnected(bytes)),
    };
    if let Err(e) = result {
        let message = format!("browser command queue unavailable: {e}");
        fail_locked(&mut q, message.clone());
        anyhow::bail!(message);
    }
    Ok(())
}
fn frame_is_bgra(format: Option<&Value>) -> anyhow::Result<bool> {
    match format {
        None | Some(Value::Null) => Ok(false),
        Some(Value::String(s)) if s == "rgba" => Ok(false),
        Some(Value::String(s)) if s == "bgra" => Ok(true),
        Some(other) => anyhow::bail!("unsupported browser frame format: {other}"),
    }
}
fn frame_size(width: u64, height: u64, bytes: u64) -> Option<usize> {
    let expected = width.checked_mul(height)?.checked_mul(4)?;
    if width == 0
        || height == 0
        || width > u32::MAX as u64
        || height > u32::MAX as u64
        || bytes != expected
        || bytes > MAX_FRAME as u64
    {
        None
    } else {
        Some(bytes as usize)
    }
}
fn read_output(output: impl Read, incoming: Arc<Mutex<Incoming>>) {
    let pool = incoming.lock().unwrap().pool.clone();
    let result = (|| -> anyhow::Result<()> {
        let mut reader = BufReader::new(output);
        loop {
            let mut line = Vec::new();
            let n = (&mut reader)
                .take((MAX_LINE + 1) as u64)
                .read_until(b'\n', &mut line)?;
            if n == 0 {
                anyhow::bail!("browser helper exited");
            }
            if n > MAX_LINE || line.last() != Some(&b'\n') {
                anyhow::bail!("browser helper sent an oversized or incomplete message");
            }
            let event: Value = serde_json::from_slice(&line)?;
            if event["event"] == "frame" {
                let id = event["id"]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("frame missing id"))?;
                let w = event["width"].as_u64().unwrap_or(0);
                let h = event["height"].as_u64().unwrap_or(0);
                let len = frame_size(w, h, event["bytes"].as_u64().unwrap_or(0))
                    .ok_or_else(|| anyhow::anyhow!("invalid browser frame size"))?;
                let private = event["private"].as_bool().unwrap_or(false);
                let bgra = frame_is_bgra(event.get("format"))?;
                let mut pixels = pool.take(len);
                reader.read_exact(&mut pixels)?;
                let displaced = {
                    let mut incoming = incoming.lock().unwrap();
                    if !incoming.wake.contains_key(&id) {
                        drop(incoming);
                        if !private {
                            pool.put(pixels);
                        }
                        continue;
                    }
                    let displaced = incoming.frames.insert(
                        id,
                        Frame {
                            private,
                            bgra,
                            width: w as u32,
                            height: h as u32,
                            pixels,
                        },
                    );
                    if let Some(tx) = incoming.wake.get_mut(&id) {
                        let _ = tx.try_send(());
                    }
                    displaced
                };
                if let Some(old) = displaced {
                    pool.recycle_frame(old);
                }
            } else {
                let mut q = incoming.lock().unwrap();
                if !event["id"]
                    .as_u64()
                    .is_some_and(|id| q.wake.contains_key(&id))
                {
                    continue;
                }
                if q.events.len() >= MAX_EVENTS {
                    anyhow::bail!("browser helper event queue overflow");
                }
                let id = event["id"].as_u64().unwrap();
                q.events.push_back(event);
                if let Some(tx) = q.wake.get_mut(&id) {
                    let _ = tx.try_send(());
                }
            }
        }
    })();
    fail(&incoming, result.unwrap_err().to_string());
}
fn process(data: PathBuf, cache: PathBuf) -> anyhow::Result<Rc<RefCell<Process>>> {
    use std::os::unix::fs::DirBuilderExt;
    for path in [&data, &cache] {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
    }
    PROCESS.with(|slot| {
        if let Some(p) = slot.borrow().as_ref() {
            if p.borrow().profile != (data.clone(), cache.clone()) {
                anyhow::bail!("browser helper already uses a different profile");
            }
            if p.borrow().incoming.lock().unwrap().failure.is_some() {
                anyhow::bail!("browser helper has exited");
            }
            return Ok(p.clone());
        }
        let path = std::env::var_os("MONITTER_NATIVE_BROWSER_HELPER")
            .map(PathBuf::from)
            .unwrap_or(std::env::current_exe()?.with_file_name("monitter-native-browser"));
        let mut child = Command::new(path)
            .arg("--data-path")
            .arg(&data)
            .arg("--cache-path")
            .arg(&cache)
            .env("QT_QPA_PLATFORM", "offscreen")
            // GPUI supplies each pane's physical scale explicitly.
            .env("QT_SCALE_FACTOR", "1")
            .env_remove("QT_SCREEN_SCALE_FACTORS")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("helper stdin unavailable"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("helper stdout unavailable"))?;
        let (input, rx) = sync_channel::<Vec<u8>>(256);
        let pool = Arc::new(FramePool::default());
        let incoming = Arc::new(Mutex::new(Incoming {
            input: Some(input),
            pool: pool.clone(),
            ..Incoming::default()
        }));
        let reader = incoming.clone();
        std::thread::spawn(move || read_output(output, reader));
        let writer_state = incoming.clone();
        std::thread::spawn(move || {
            for bytes in rx {
                if writer_state.lock().unwrap().failure.is_some() {
                    break;
                }
                if let Err(error) = stdin.write_all(&bytes).and_then(|_| stdin.flush()) {
                    fail(&writer_state, format!("browser helper input: {error}"));
                    break;
                }
            }
        });
        let monitor = incoming.clone();
        std::thread::spawn(move || match child.wait() {
            Ok(status) => fail(&monitor, format!("browser helper exited: {status}")),
            Err(e) => fail(&monitor, format!("browser helper wait failed: {e}")),
        });
        let p = Rc::new(RefCell::new(Process {
            incoming,
            pool,
            next_id: 1,
            profile: (data, cache),
        }));
        *slot.borrow_mut() = Some(p.clone());
        Ok(p)
    })
}
type Callback = Box<dyn Fn(String)>;
struct ViewState {
    id: u64,
    process: Rc<RefCell<Process>>,
    pool: Arc<FramePool>,
    callback: Box<dyn Fn(NativeEvent, &mut App)>,
    callbacks: RefCell<HashMap<u64, Callback>>,
    next_request: Cell<u64>,
    loading: Cell<bool>,
    audible: Cell<bool>,
    rendered: RefCell<Option<Rendered>>,
    failure_reported: Cell<bool>,
    context_senders: RefCell<Vec<futures::channel::mpsc::UnboundedSender<(f64, f64)>>>,
    observer: RefCell<Option<gpui::WeakEntity<WebView>>>,
}
impl Drop for ViewState {
    fn drop(&mut self) {
        let _ = send(&self.process, json!({"op":"close","id":self.id}));
        let queued = {
            let p = self.process.borrow();
            let mut incoming = p.incoming.lock().unwrap();
            incoming.wake.remove(&self.id);
            incoming
                .events
                .retain(|e| e["id"].as_u64() != Some(self.id));
            incoming.frames.remove(&self.id)
        };
        if let Some(frame) = queued {
            self.pool.recycle_frame(frame);
        }
        if let Some(rendered) = self.rendered.borrow_mut().take() {
            self.pool.recycle_image(rendered.private, rendered.image);
        }
    }
}
#[derive(Clone)]
pub struct NativeWebView(Rc<ViewState>);
impl NativeWebView {
    pub fn new(
        data_path: PathBuf,
        cache_path: PathBuf,
        events: impl Fn(NativeEvent, &mut App) + 'static,
        cx: &mut App,
    ) -> anyhow::Result<Self> {
        let process = process(data_path, cache_path)?;
        let id = {
            let mut p = process.borrow_mut();
            let id = p.next_id;
            p.next_id += 1;
            id
        };
        let (wake, mut receiver) = futures::channel::mpsc::channel(1);
        process
            .borrow()
            .incoming
            .lock()
            .unwrap()
            .wake
            .insert(id, wake);
        if let Err(error) = send(&process, json!({"op":"create","id":id})) {
            process.borrow().incoming.lock().unwrap().wake.remove(&id);
            return Err(error);
        }
        let pool = process.borrow().pool.clone();
        let view = Self(Rc::new(ViewState {
            id,
            process,
            pool: pool.clone(),
            callback: Box::new(events),
            callbacks: RefCell::new(HashMap::new()),
            next_request: Cell::new(1),
            loading: Cell::new(false),
            audible: Cell::new(false),
            rendered: RefCell::new(None),
            failure_reported: Cell::new(false),
            context_senders: RefCell::new(Vec::new()),
            observer: RefCell::new(None),
        }));
        let weak = Rc::downgrade(&view.0);
        cx.spawn(async move |cx| {
            while receiver.next().await.is_some() {
                let Some(state) = weak.upgrade() else {
                    break;
                };
                let frame = cx.update(|cx| NativeWebView(state).poll(cx));
                let Some(frame) = frame else { continue };
                let rendered = if frame.bgra {
                    // Native BGRA frames need no channel swap, so wrap them
                    // inline without an extra background thread-pool hop.
                    Rendered::new(frame)
                } else {
                    // One conversion in flight per view. While it runs, read_output
                    // replaces the queued frame and GPUI remains free to handle input.
                    cx.background_executor()
                        .spawn(async move { Rendered::new(frame) })
                        .await
                };
                let Some(state) = weak.upgrade() else {
                    if let Some(rendered) = rendered {
                        pool.recycle_image(rendered.private, rendered.image);
                    }
                    break;
                };
                let previous = std::mem::replace(&mut *state.rendered.borrow_mut(), rendered);
                if let Some(previous) = previous {
                    pool.recycle_image(previous.private, previous.image);
                }
                let observer = state.observer.borrow().clone();
                if let Some(observer) = observer {
                    let _ = observer.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
        Ok(view)
    }
    fn cmd(&self, mut value: Value) -> anyhow::Result<()> {
        value["id"] = json!(self.0.id);
        send(&self.0.process, value)
    }
    pub fn load_url(&self, url: &str) -> anyhow::Result<()> {
        self.cmd(json!({"op":"load","url":url}))
    }
    pub fn toggle_bitwarden(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"bitwarden"}))
    }
    pub fn reload(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"reload"}))
    }
    pub fn go_back(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"back"}))
    }
    pub fn go_forward(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"forward"}))
    }
    pub fn stop(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"stop"}))
    }
    pub fn focus(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"focus","value":true}))
    }
    pub fn focus_parent(&self) -> anyhow::Result<()> {
        self.cmd(json!({"op":"focus","value":false}))
    }
    pub fn set_visible(&self, value: bool) -> anyhow::Result<()> {
        self.cmd(json!({"op":"visible","value":value}))
    }
    pub fn is_loading(&self) -> bool {
        self.0.loading.get()
    }
    pub fn is_audible(&self) -> bool {
        self.0.audible.get()
    }
    pub fn evaluate_script(&self, script: &str) -> anyhow::Result<()> {
        self.cmd(json!({"op":"eval","request":0,"script":script}))
    }
    pub fn evaluate_script_with_callback(
        &self,
        script: &str,
        callback: impl Fn(String) + 'static,
    ) -> anyhow::Result<()> {
        let id = self.0.next_request.get();
        self.0.next_request.set(id + 1);
        self.0.callbacks.borrow_mut().insert(id, Box::new(callback));
        if let Err(e) = self.cmd(json!({"op":"eval","request":id,"script":script})) {
            self.0.callbacks.borrow_mut().remove(&id);
            return Err(e);
        }
        Ok(())
    }
    pub fn context_clicks(&self) -> futures::channel::mpsc::UnboundedReceiver<(f64, f64)> {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        self.0.context_senders.borrow_mut().push(tx);
        rx
    }
    pub fn snapshot_rgba(&self) -> Option<image::RgbaImage> {
        self.0.rendered.borrow().as_ref()?.snapshot()
    }
    pub fn current_frame(&self) -> Option<image::RgbaImage> {
        self.snapshot_rgba()
    }
    fn poll(&self, cx: &mut App) -> Option<Frame> {
        let (frame, events, failure) = {
            let p = self.0.process.borrow();
            let mut q = p.incoming.lock().unwrap();
            let frame = q.frames.remove(&self.0.id);
            let mut events = Vec::new();
            let mut keep = VecDeque::new();
            while let Some(e) = q.events.pop_front() {
                if e["id"].as_u64() == Some(self.0.id) {
                    events.push(e)
                } else {
                    keep.push_back(e)
                }
            }
            q.events = keep;
            (frame, events, q.failure.clone())
        };
        for e in events {
            let s = |key: &str| e[key].as_str().unwrap_or_default().to_owned();
            let event = match e["event"].as_str().unwrap_or_default() {
                "load" => {
                    let loading = e["loading"].as_bool().unwrap_or(false);
                    self.0.loading.set(loading);
                    Some(NativeEvent::Load {
                        loading,
                        url: s("url"),
                    })
                }
                "location" => Some(NativeEvent::Location(s("url"))),
                "title" => Some(NativeEvent::Title(s("title"))),
                "audible" => {
                    self.0.audible.set(e["audible"].as_bool().unwrap_or(false));
                    None
                }
                "error" => Some(NativeEvent::Error(s("message"))),
                "clipboard" => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(s("text")));
                    None
                }
                "eval" => {
                    let callback = self
                        .0
                        .callbacks
                        .borrow_mut()
                        .remove(&e["request"].as_u64().unwrap_or(0));
                    if let Some(cb) = callback {
                        cb(e["value"].to_string());
                    }
                    None
                }
                _ => None,
            };
            if let Some(event) = event {
                (self.0.callback)(event, cx);
            }
        }
        if let Some(failure) = failure {
            if !self.0.failure_reported.replace(true) {
                self.0.callbacks.borrow_mut().clear();
                (self.0.callback)(NativeEvent::Error(failure), cx);
            }
        }
        frame
    }
}
#[derive(Clone)]
pub struct WebViewHandle(NativeWebView);
impl WebViewHandle {
    pub fn raw(&self) -> &NativeWebView {
        &self.0
    }
}
pub struct WebView {
    raw: NativeWebView,
    focus: FocusHandle,
    visible: Cell<bool>,
    bounds: Bounds<Pixels>,
    geometry: Cell<Option<(u32, u32, u32)>>,
    marked: String,
    marked_selection: std::ops::Range<usize>,
    painted_image: Option<(bool, Arc<RenderImage>)>,
    cleanup: Option<gpui::Subscription>,
}
impl WebView {
    pub fn new(raw: NativeWebView, _window: &mut Window, cx: &mut App) -> Self {
        let _ = raw.set_visible(false);
        Self {
            raw,
            focus: cx.focus_handle(),
            visible: Cell::new(false),
            bounds: Bounds::default(),
            geometry: Cell::new(None),
            marked: String::new(),
            marked_selection: 0..0,
            painted_image: None,
            cleanup: None,
        }
    }
    pub fn raw(&self) -> &NativeWebView {
        &self.raw
    }
    pub fn handle(&self) -> WebViewHandle {
        WebViewHandle(self.raw.clone())
    }
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn set_visible(&self, value: bool) -> anyhow::Result<()> {
        self.raw.set_visible(value)?;
        let previous = self.visible.replace(value);
        #[cfg(feature = "performance-profiling")]
        if previous != value {
            if value {
                SHOW_TRANSITIONS.fetch_add(1, Ordering::Relaxed);
            } else {
                HIDE_TRANSITIONS.fetch_add(1, Ordering::Relaxed);
            }
        }
        #[cfg(not(feature = "performance-profiling"))]
        let _ = previous;
        Ok(())
    }
    pub fn show(&mut self) {
        let _ = self.set_visible(true);
    }
    pub fn hide(&mut self) {
        let _ = self.set_visible(false);
    }
    pub fn invalidate_native_bounds(&mut self) {
        self.geometry.set(None);
    }
    pub fn load_url(&mut self, url: &str) {
        let _ = self.raw.load_url(url);
    }
    pub fn back(&mut self) -> anyhow::Result<()> {
        self.raw.go_back()
    }
}
impl Drop for WebView {
    fn drop(&mut self) {
        self.hide();
    }
}
impl std::ops::Deref for WebView {
    type Target = NativeWebView;
    fn deref(&self) -> &NativeWebView {
        &self.raw
    }
}
impl Focusable for WebView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl EventEmitter<DismissEvent> for WebView {}
fn modifiers(m: gpui::Modifiers) -> Vec<&'static str> {
    let mut v = Vec::new();
    if m.shift {
        v.push("shift")
    }
    if m.control {
        v.push("control")
    }
    if m.alt {
        v.push("alt")
    }
    if m.platform {
        v.push("meta")
    }
    v
}
fn button(b: MouseButton) -> &'static str {
    match b {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
        _ => "left",
    }
}
fn app_shortcut(k: &gpui::Keystroke) -> bool {
    // Super is Monitter's Command modifier. Let the host dispatch it without
    // also sending a Meta keystroke into the embedded page.
    k.modifiers.platform || (k.modifiers.control && matches!(k.key.as_str(), "l" | "r" | "w" | "t"))
        || (k.modifiers.alt && matches!(k.key.as_str(), "left" | "right"))
}
fn xy(bounds: Bounds<Pixels>, p: gpui::Point<Pixels>) -> (f32, f32) {
    (
        f32::from(p.x - bounds.origin.x),
        f32::from(p.y - bounds.origin.y),
    )
}
impl Render for WebView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        *self.raw.0.observer.borrow_mut() = Some(cx.entity().downgrade());
        let rendered = self
            .raw
            .0
            .rendered
            .borrow()
            .as_ref()
            .map(|rendered| (rendered.private, rendered.image.clone()));
        // Frame IDs are unique. Retire the previous GPU atlas allocation as
        // soon as a new frame replaces it, including when the pane closes.
        if self.cleanup.is_none() {
            let host = window.window_handle();
            let pool = self.raw.0.pool.clone();
            self.cleanup = Some(cx.on_release(move |view, cx| {
                if let Some((private, image)) = view.painted_image.take() {
                    let pool = pool.clone();
                    cx.defer(move |cx| {
                        let _ = host.update(cx, |_, window, _| window.drop_image(image.clone()));
                        pool.recycle_image(private, image);
                    });
                }
            }));
        }
        if self.painted_image.as_ref().map(|(_, image)| image.id)
            != rendered.as_ref().map(|(_, image)| image.id)
        {
            if let Some((private, previous)) = self.painted_image.take() {
                let _ = window.drop_image(previous.clone());
                self.raw.0.pool.recycle_image(private, previous);
            }
            self.painted_image = rendered.clone();
        }
        let handle = self.focus.clone();
        let raw = self.raw.clone();
        let raw_down = raw.clone();
        let raw_up = raw.clone();
        let raw_move = raw.clone();
        let raw_wheel = raw.clone();
        let raw_middle_down = raw.clone();
        let raw_middle_up = raw.clone();
        let raw_key = raw.clone();
        let raw_key_up = raw.clone();
        let bounds = self.bounds;
        let entity = cx.entity();
        let paint_entity = entity.clone();
        let paint_focus = self.focus.clone();
        let mut content = div().track_focus(&self.focus).size_full().relative()
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| { handle.focus(window, cx); let _ = raw_down.focus(); let (x,y)=xy(bounds,e.position); let _=raw_down.cmd(json!({"op":"mouse","kind":"press","x":x,"y":y,"button":button(e.button),"buttons":[button(e.button)],"modifiers":modifiers(e.modifiers)})); })
            .on_mouse_up(MouseButton::Left, move |e: &MouseUpEvent, _, _| { let (x,y)=xy(bounds,e.position); let _=raw_up.cmd(json!({"op":"mouse","kind":"release","x":x,"y":y,"button":button(e.button),"buttons":[],"modifiers":modifiers(e.modifiers)})); })
            .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, _, cx| { let (x,y)=xy(bounds,e.position); let w=f32::from(bounds.size.width).max(1.); let h=f32::from(bounds.size.height).max(1.); raw.0.context_senders.borrow_mut().retain(|s| s.unbounded_send(((x/w) as f64,(y/h) as f64)).is_ok()); cx.stop_propagation(); })
            .on_mouse_down(MouseButton::Middle, move |e: &MouseDownEvent, _, _| { let (x,y)=xy(bounds,e.position); let _=raw_middle_down.cmd(json!({"op":"mouse","kind":"press","x":x,"y":y,"button":"middle","buttons":["middle"],"modifiers":modifiers(e.modifiers)})); })
            .on_mouse_up(MouseButton::Middle, move |e: &MouseUpEvent, _, _| { let (x,y)=xy(bounds,e.position); let _=raw_middle_up.cmd(json!({"op":"mouse","kind":"release","x":x,"y":y,"button":"middle","buttons":[],"modifiers":modifiers(e.modifiers)})); })
            .on_mouse_move(move |e: &MouseMoveEvent, _, _| { let (x,y)=xy(bounds,e.position); let buttons: Vec<_> = e.pressed_button.map(button).into_iter().collect(); let _=raw_move.cmd(json!({"op":"mouse","kind":"move","x":x,"y":y,"button":"","buttons":buttons,"modifiers":modifiers(e.modifiers)})); })
            .on_scroll_wheel(move |e: &ScrollWheelEvent, _, _| { let (x,y)=xy(bounds,e.position); let (dx,dy)=match e.delta { ScrollDelta::Pixels(p)=>(f32::from(p.x),f32::from(p.y)), ScrollDelta::Lines(p)=>(p.x*40.,p.y*40.) }; let _=raw_wheel.cmd(json!({"op":"wheel","x":x,"y":y,"dx":dx,"dy":dy,"modifiers":modifiers(e.modifiers)})); })
            .on_key_down(move |e: &KeyDownEvent, _, cx| { let k=&e.keystroke; if app_shortcut(k) { return; }
                if k.modifiers.control && k.modifiers.shift && !k.modifiers.alt && k.key.eq_ignore_ascii_case("y") {
                    if !e.is_held { let _ = raw_key.toggle_bitwarden(); }
                    cx.stop_propagation();
                    return;
                }
                if k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform { let action = match k.key.as_str() { "c" => Some("copy"), "x" => Some("cut"), "v" => Some("paste"), "a" => Some("selectAll"), _ => None }; if let Some(action) = action { let text = if action == "paste" { cx.read_from_clipboard().and_then(|v| v.text()).unwrap_or_default() } else { String::new() }; let _ = raw_key.cmd(json!({"op":"edit","action":action,"text":text})); cx.stop_propagation(); return; } } if e.prefer_character_input || (!k.modifiers.control && !k.modifiers.alt && (k.key.chars().count() == 1 || k.key == "space")) { return; } let _=raw_key.cmd(json!({"op":"key","kind":"press","key":k.key,"text":k.key_char.as_deref().unwrap_or(""),"modifiers":modifiers(k.modifiers)})); })
            .on_key_up(move |e: &KeyUpEvent, _, _| { let k=&e.keystroke; if app_shortcut(k) { return; } let _=raw_key_up.cmd(json!({"op":"key","kind":"release","key":k.key,"text":k.key_char.as_deref().unwrap_or(""),"modifiers":modifiers(k.modifiers)})); });
        if let Some((_, image)) = rendered {
            content = content.child(img(image).size_full());
        }
        content.child(
            canvas(
                move |bounds, window, cx| {
                    entity.update(cx, |view, _| {
                        view.bounds = bounds;
                        let w = f32::from(bounds.size.width).max(0.) as u32;
                        let h = f32::from(bounds.size.height).max(0.) as u32;
                        let scale = window.scale_factor();
                        let key = (w, h, scale.to_bits());
                        if w > 0 && h > 0 && view.geometry.get() != Some(key) {
                            if view
                                .raw
                                .cmd(json!({"op":"resize","width":w,"height":h,"scale":scale}))
                                .is_ok()
                            {
                                view.geometry.set(Some(key));
                                #[cfg(feature = "performance-profiling")]
                                BOUNDS_WRITES.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    });
                },
                move |bounds, _, window, cx| {
                    window.handle_input(
                        &paint_focus,
                        gpui::ElementInputHandler::new(bounds, paint_entity.clone()),
                        cx,
                    );
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_frame_lengths() {
        assert_eq!(frame_size(10, 20, 800), Some(800));
        assert_eq!(frame_size(0, 20, 0), None);
        assert_eq!(frame_size(10, 20, 799), None);
        assert_eq!(frame_size(u64::MAX, 2, 0), None);
        assert_eq!(frame_size(8192, 8192, 8192 * 8192 * 4), None);
    }
    fn frame(private: bool) -> Frame {
        Frame {
            private,
            bgra: false,
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
        }
    }
    #[test]
    fn snapshot_restores_exact_rgba_pixels() {
        let rendered = Rendered::new(frame(false)).unwrap();
        assert_eq!(
            rendered.image.as_bytes(0),
            Some(&[3, 2, 1, 4, 7, 6, 5, 8][..])
        );
        // Repeated snapshots must not disturb the retained image.
        for _ in 0..2 {
            let snapshot = rendered.snapshot().unwrap();
            assert_eq!(snapshot.dimensions(), (2, 1));
            assert_eq!(snapshot.into_raw(), frame(false).pixels);
        }
    }
    #[test]
    fn bgra_frames_skip_channel_swap_and_snapshot_returns_rgba() {
        let raw = vec![3, 2, 1, 4, 7, 6, 5, 8];
        let ptr = raw.as_ptr();
        let rendered = Rendered::new(Frame {
            private: false,
            bgra: true,
            width: 2,
            height: 1,
            pixels: raw,
        })
        .unwrap();
        assert_eq!(
            rendered.image.as_bytes(0),
            Some(&[3, 2, 1, 4, 7, 6, 5, 8][..])
        );
        assert_eq!(rendered.image.as_bytes(0).unwrap().as_ptr(), ptr);
        let snapshot = rendered.snapshot().unwrap();
        assert_eq!(snapshot.dimensions(), (2, 1));
        assert_eq!(snapshot.into_raw(), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }
    #[test]
    fn private_frames_are_never_snapshotable() {
        assert!(Rendered::new(frame(true)).unwrap().snapshot().is_none());
        let mut retained = Rendered::new(frame(false));
        assert!(retained.as_ref().unwrap().snapshot().is_some());
        retained = Rendered::new(frame(true));
        assert!(retained.as_ref().unwrap().snapshot().is_none());
    }
    #[test]
    fn read_output_parses_bgra_rgba_default_and_rejects_unknown_format() {
        for (header, expected_bgra) in [
            (
                "{\"event\":\"frame\",\"id\":1,\"format\":\"bgra\",\"width\":1,\"height\":1,\"bytes\":4}\n",
                true,
            ),
            (
                "{\"event\":\"frame\",\"id\":1,\"format\":\"rgba\",\"width\":1,\"height\":1,\"bytes\":4}\n",
                false,
            ),
            (
                "{\"event\":\"frame\",\"id\":1,\"width\":1,\"height\":1,\"bytes\":4}\n",
                false,
            ),
        ] {
            let incoming = Arc::new(Mutex::new(Incoming::default()));
            let (wake, _receiver) = futures::channel::mpsc::channel(1);
            incoming.lock().unwrap().wake.insert(1, wake);
            let mut bytes = header.as_bytes().to_vec();
            bytes.extend_from_slice(&[10, 20, 30, 40]);
            read_output(std::io::Cursor::new(bytes), incoming.clone());
            let q = incoming.lock().unwrap();
            let frame = q.frames.get(&1).expect("frame queued");
            assert_eq!(frame.bgra, expected_bgra);
            assert_eq!(frame.pixels, vec![10, 20, 30, 40]);
        }

        let incoming = Arc::new(Mutex::new(Incoming::default()));
        let (wake, _receiver) = futures::channel::mpsc::channel(1);
        incoming.lock().unwrap().wake.insert(1, wake);
        let mut bytes =
            b"{\"event\":\"frame\",\"id\":1,\"format\":\"rgb24\",\"width\":1,\"height\":1,\"bytes\":4}\n"
                .to_vec();
        bytes.extend_from_slice(&[10, 20, 30, 40]);
        read_output(std::io::Cursor::new(bytes), incoming.clone());
        let q = incoming.lock().unwrap();
        assert!(q.frames.is_empty());
        assert!(
            q.failure
                .as_deref()
                .is_some_and(|msg| msg.contains("unsupported browser frame format"))
        );
    }
    #[test]
    fn frame_pool_reuses_two_slots_and_drops_oversized_buffers_on_shrink() {
        let pool = FramePool::default();
        let a = vec![1u8; 4096];
        let b = vec![2u8; 4096];
        let c = vec![3u8; 4096];
        let ptr_a = a.as_ptr();
        let ptr_b = b.as_ptr();
        pool.put(a);
        pool.put(b);
        pool.put(c);
        assert_eq!(pool.buffers.lock().unwrap().len(), FRAME_POOL_SLOTS);

        let r1 = pool.take(4096);
        let r2 = pool.take(4096);
        assert!(r1.as_ptr() == ptr_a || r1.as_ptr() == ptr_b);
        assert!(r2.as_ptr() == ptr_a || r2.as_ptr() == ptr_b);
        assert_ne!(r1.as_ptr(), r2.as_ptr());

        // Oversized buffer beyond 2x + shrink floor is released instead of pinned.
        let huge = vec![9u8; 4 * 1024 * 1024];
        let huge_ptr = huge.as_ptr();
        pool.put(huge);
        let small = pool.take(4096);
        assert_eq!(small.len(), 4096);
        assert_ne!(small.as_ptr(), huge_ptr);
        assert!(small.capacity() < 4 * 1024 * 1024);
    }
    #[test]
    fn recycle_image_requires_unique_ownership_and_skips_private_frames() {
        let pool = FramePool::default();
        let rendered = Rendered::new(Frame {
            private: false,
            bgra: true,
            width: 2,
            height: 1,
            pixels: vec![3, 2, 1, 4, 7, 6, 5, 8],
        })
        .unwrap();
        let ptr = rendered.image.as_bytes(0).unwrap().as_ptr();
        let shared = rendered.image.clone();
        // While another Arc clone exists, recycle_image must not touch the buffer.
        pool.recycle_image(false, rendered.image);
        assert!(pool.buffers.lock().unwrap().is_empty());
        assert_eq!(shared.as_bytes(0), Some(&[3, 2, 1, 4, 7, 6, 5, 8][..]));

        // Once uniquely owned, the exact Vec<u8> returns to the pool.
        pool.recycle_image(false, shared);
        assert_eq!(pool.buffers.lock().unwrap().len(), 1);
        let reused = pool.take(8);
        assert_eq!(reused.as_ptr(), ptr);

        // Private frames are never retained in the shared pool.
        let private = Rendered::new(Frame {
            private: true,
            bgra: true,
            width: 2,
            height: 1,
            pixels: vec![9; 8],
        })
        .unwrap();
        pool.recycle_image(true, private.image);
        assert!(pool.buffers.lock().unwrap().is_empty());
    }
    #[test]
    fn overwritten_queued_frame_returns_buffer_to_pool() {
        let incoming = Arc::new(Mutex::new(Incoming::default()));
        let (wake, _receiver) = futures::channel::mpsc::channel(1);
        incoming.lock().unwrap().wake.insert(1, wake);
        let header =
            b"{\"event\":\"frame\",\"id\":1,\"format\":\"bgra\",\"width\":1,\"height\":1,\"bytes\":4}\n";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(header);
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        bytes.extend_from_slice(header);
        bytes.extend_from_slice(&[5, 6, 7, 8]);
        read_output(std::io::Cursor::new(bytes), incoming.clone());
        let q = incoming.lock().unwrap();
        assert_eq!(q.frames.get(&1).unwrap().pixels, vec![5, 6, 7, 8]);
        assert_eq!(q.pool.buffers.lock().unwrap().len(), 1);
    }
    #[test]
    fn fail_closes_input_channel_immediately() {
        let (tx, rx) = sync_channel::<Vec<u8>>(4);
        let incoming = Arc::new(Mutex::new(Incoming {
            input: Some(tx),
            ..Incoming::default()
        }));
        fail(&incoming, "helper failed".into());
        assert!(rx.recv().is_err());
        assert_eq!(
            incoming.lock().unwrap().failure.as_deref(),
            Some("helper failed")
        );
    }
    #[test]
    fn truncated_frame_fails_without_being_queued() {
        let incoming = Arc::new(Mutex::new(Incoming::default()));
        let (wake, _receiver) = futures::channel::mpsc::channel(1);
        incoming.lock().unwrap().wake.insert(1, wake);
        let mut bytes =
            b"{\"event\":\"frame\",\"id\":1,\"width\":2,\"height\":2,\"bytes\":16}\n".to_vec();
        bytes.extend_from_slice(&[7; 15]);
        read_output(std::io::Cursor::new(bytes), incoming.clone());
        let q = incoming.lock().unwrap();
        assert!(q.frames.is_empty());
        assert_eq!(q.failure.as_deref(), Some("failed to fill whole buffer"));
    }
}

#[cfg(feature = "performance-profiling")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "performance-profiling")]
static BOUNDS_WRITES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "performance-profiling")]
static SHOW_TRANSITIONS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "performance-profiling")]
static HIDE_TRANSITIONS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "performance-profiling")]
#[derive(Clone, Copy, Debug, Default)]
pub struct PerformanceCounts {
    pub bounds_writes: u64,
    pub show_transitions: u64,
    pub hide_transitions: u64,
}
#[cfg(feature = "performance-profiling")]
pub fn performance_counts() -> PerformanceCounts {
    PerformanceCounts {
        bounds_writes: BOUNDS_WRITES.load(Ordering::Relaxed),
        show_transitions: SHOW_TRANSITIONS.load(Ordering::Relaxed),
        hide_transitions: HIDE_TRANSITIONS.load(Ordering::Relaxed),
    }
}

impl gpui::EntityInputHandler for WebView {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        actual: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let units: Vec<_> = self.marked.encode_utf16().collect();
        let start = range.start.min(units.len());
        let end = range.end.max(start).min(units.len());
        *actual = Some(start..end);
        String::from_utf16(&units[start..end]).ok()
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::UTF16Selection> {
        Some(gpui::UTF16Selection {
            range: self.marked_selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked.clear();
        self.marked_selection = 0..0;
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<std::ops::Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.marked.clear();
        self.marked_selection = 0..0;
        let _ = self
            .raw
            .cmd(json!({"op":"text","text":text}));
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selection: Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        let mut units: Vec<_> = self.marked.encode_utf16().collect();
        let range = range.unwrap_or(0..units.len());
        let start = range.start.min(units.len());
        let end = range.end.max(start).min(units.len());
        units.splice(start..end, text.encode_utf16());
        self.marked = String::from_utf16_lossy(&units);
        let len = units.len();
        self.marked_selection = selection
            .map(|r| r.start.min(len)..r.end.min(len))
            .unwrap_or(len..len);
    }
    fn bounds_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}
