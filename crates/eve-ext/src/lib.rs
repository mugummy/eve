//! 브라우저 전체 확장 실행기 (명세 4절).
//!
//! - 확장마다 QuickJS `Runtime` 하나: 메모리 한도(8 MB)·시간 한도(사건 하나 50 ms)가 확장별로 걸린다
//! - 앱을 모른다: 앱이 사건과 지금 상태([`World`])를 주면 확장이 낸 요청([`Request`])을 돌려준다
//! - 확장이 선언한 버튼·패널·명령·단축키는 [`Host::ui`]로 읽어 앱이 Eve 디자인 부품으로 그린다
//! - JS 쪽 `eve.*`는 머리말 JS(`api.rs`)가 네이티브 함수 하나(`__eve.call`) 위에 만든다

mod api;
mod model;

pub use model::*;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{Context, Ctx, Exception, Function, Runtime};
use serde_json::Value;

use api::State;

/// 확장마다 메모리 한도
pub const MEMORY_LIMIT: usize = 8 << 20;
/// 사건 하나 처리 시간 한도
pub const TIME_LIMIT: Duration = Duration::from_millis(50);
/// 연달아 이만큼 실패하면 끈다
pub const MAX_STRIKES: u8 = 3;
const STACK_LIMIT: usize = 512 << 10;

struct Ext {
    // ctx가 rt보다 먼저 사라져야 한다 (필드 순서대로 drop)
    ctx: Context,
    rt: Runtime,
    st: Rc<RefCell<State>>,
    deadline: Rc<Cell<Instant>>,
    strikes: u8,
}

/// 확장 실행기. 앱의 UI 스레드에서 쓴다 (사건 하나는 50 ms 안에 끝난다)
#[derive(Default)]
pub struct Host {
    exts: Vec<Ext>,
    keys: Rc<RefCell<HashMap<char, (String, String)>>>,
    faults: Vec<(String, String)>,
}

/// JS 예외를 글로
fn error_text(c: &Ctx<'_>, e: rquickjs::Error) -> String {
    if !matches!(e, rquickjs::Error::Exception) {
        return e.to_string();
    }
    let v = c.catch();
    if let Some(x) = v.as_exception() {
        return x.message().unwrap_or_else(|| "오류".into());
    }
    v.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "오류".into())
}

impl Host {
    pub fn new() -> Host {
        Host::default()
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.exts.iter().position(|e| e.st.borrow().id == id)
    }

    /// 확장을 올리고 `start` 사건을 보낸다. 같은 id가 있으면 먼저 내린다.
    /// 코드나 `start`가 실패하면 올리지 않는다
    pub fn load(&mut self, spec: Spec, data: Value) -> Result<(), String> {
        if let Some(p) = spec.perms.iter().find(|p| !perm_known(p)) {
            return Err(format!("모르는 권한: {p}"));
        }
        self.unload(&spec.id);
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(MEMORY_LIMIT);
        rt.set_max_stack_size(STACK_LIMIT);
        let deadline = Rc::new(Cell::new(Instant::now() + TIME_LIMIT));
        let d = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > d.get())));
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        let st = Rc::new(RefCell::new(State {
            id: spec.id.clone(),
            name: spec.name.clone(),
            perms: spec.perms.iter().cloned().collect::<HashSet<_>>(),
            ui: ExtUi::default(),
            data_size: api::size_of(&data),
            data: match data {
                Value::Object(m) => m,
                _ => Default::default(),
            },
            data_dirty: false,
            alarms: HashMap::new(),
            pending: vec![],
            world: World::default(),
            now: Instant::now(),
            opens: Default::default(),
            notifies: Default::default(),
            rejected: None,
            keys: self.keys.clone(),
        }));
        let s2 = st.clone();
        let setup = ctx.with(|c| -> Result<(), String> {
            let f = Function::new(
                c.clone(),
                move |c: Ctx<'_>, name: String, args: String| -> rquickjs::Result<Option<String>> {
                    // 1 MB 넘는 인자는 읽지도 않는다 (저장소 한도와 같은 크기)
                    if args.len() > api::MAX_STORAGE + 1024 {
                        return Err(Exception::throw_message(&c, "값이 너무 큽니다 (1 MB 넘음)"));
                    }
                    let a: Vec<Value> = serde_json::from_str(&args).unwrap_or_default();
                    // 재진입은 없다 (네이티브 함수는 JS를 부르지 않는다)
                    match s2.borrow_mut().call(&name, &a) {
                        Ok(v) => Ok(v.map(|v| v.to_string())),
                        Err(m) => Err(Exception::throw_message(&c, &m)),
                    }
                },
            )
            .map_err(|e| e.to_string())?;
            c.globals().set("__eve_call", f).map_err(|e| e.to_string())?;
            c.eval::<(), _>(api::PRELUDE).map_err(|e| error_text(&c, e))?;
            Ok(())
        });
        setup?;
        deadline.set(Instant::now() + TIME_LIMIT);
        let code = ctx.with(|c| c.eval::<(), _>(spec.code.as_str()).map_err(|e| error_text(&c, e)));
        self.exts.push(Ext { ctx, rt, st, deadline, strikes: 0 });
        let i = self.exts.len() - 1;
        let r = code.and_then(|_| self.run(i, &Event::Start, &World::default()));
        match r {
            Ok(_) => Ok(()),
            Err(e) => {
                self.unload(&spec.id);
                Err(e)
            }
        }
    }

    /// 확장을 내린다 (버튼·명령·단축키·예약이 모두 사라진다)
    pub fn unload(&mut self, id: &str) {
        if let Some(i) = self.find(id) {
            self.exts.remove(i);
            self.keys.borrow_mut().retain(|_, (owner, _)| owner != id);
        }
    }

    pub fn ids(&self) -> Vec<String> {
        self.exts.iter().map(|e| e.st.borrow().id.clone()).collect()
    }

    /// 사건 하나를 처리하고 낸 요청을 돌려준다. 실패하면 Err (strike 계산은 부르는 쪽)
    fn run(&mut self, i: usize, ev: &Event, world: &World) -> Result<Vec<Request>, String> {
        let e = &mut self.exts[i];
        let now = Instant::now();
        {
            let mut st = e.st.borrow_mut();
            st.world = world.clone();
            st.now = now;
            st.rejected = None;
        }
        let deadline = now + TIME_LIMIT;
        e.deadline.set(deadline);
        let payload = ev.payload().to_string();
        let r = e.ctx.with(|c| -> Result<(), String> {
            let f: Function = c.globals().get("__eve_dispatch").map_err(|e| e.to_string())?;
            let mut err = f.call::<_, bool>((ev.name(), payload)).map(|_| ()).map_err(|x| error_text(&c, x)).err();
            // 끝난 Promise 처리 (마감까지만)
            loop {
                if Instant::now() > deadline {
                    err.get_or_insert("시간 초과 (50 ms)".into());
                    break;
                }
                match c.drain_jobs() {
                    Ok(()) => break,
                    Err(j) => {
                        let m = j.into_value(&c).ok().and_then(|v| {
                            v.as_exception().and_then(|x| x.message()).or_else(|| v.as_string()?.to_string().ok())
                        });
                        err.get_or_insert(m.unwrap_or_else(|| "오류".into()));
                    }
                }
            }
            match err {
                Some(m) => Err(m),
                None => Ok(()),
            }
        });
        let mut st = e.st.borrow_mut();
        let reqs = std::mem::take(&mut st.pending);
        let r = r.and_then(|_| st.rejected.take().map_or(Ok(()), Err));
        drop(st);
        match r {
            Ok(()) => {
                e.strikes = 0;
                Ok(reqs)
            }
            Err(m) => {
                e.rt.run_gc();
                Err(m)
            }
        }
    }

    /// 사건을 보내고 결과를 셈한다 (실패가 쌓이면 끄고 `faults`에 남긴다)
    fn deliver(&mut self, i: usize, ev: &Event, world: &World) -> Vec<Request> {
        match self.run(i, ev, world) {
            Ok(r) => r,
            Err(m) => {
                let e = &mut self.exts[i];
                e.strikes += 1;
                let id = e.st.borrow().id.clone();
                // 실패해도 그 전에 낸 요청은 버린다 (반쯤 한 일을 하지 않게)
                if e.strikes >= MAX_STRIKES {
                    self.faults.push((id.clone(), m));
                    self.unload(&id);
                }
                vec![]
            }
        }
    }

    /// 확장 하나에 사건을 보낸다
    pub fn dispatch(&mut self, id: &str, ev: &Event, world: &World) -> Vec<Request> {
        let Some(i) = self.find(id) else { return vec![] };
        // 탭 사건에는 주소와 제목이 들어 있다: 탭을 읽을 권한이 없는 확장에는 보내지 않는다
        let tab_event = matches!(ev, Event::TabCreated(_) | Event::TabUpdated(_) | Event::TabClosed(_));
        if tab_event && !self.exts[i].st.borrow().perms.contains("tabs.read") {
            return vec![];
        }
        self.deliver(i, ev, world)
    }

    /// 모든 확장에 사건을 보낸다
    pub fn broadcast(&mut self, ev: &Event, world: &World) -> Vec<(String, Request)> {
        let mut out = vec![];
        for id in self.ids() {
            out.extend(self.dispatch(&id, ev, world).into_iter().map(|r| (id.clone(), r)));
        }
        out
    }

    /// 때가 된 예약을 처리한다
    pub fn tick(&mut self, now: Instant, world: &World) -> Vec<(String, Request)> {
        let mut due = vec![];
        for e in &self.exts {
            let mut st = e.st.borrow_mut();
            let id = st.id.clone();
            let mut fired = vec![];
            st.alarms.retain(|name, a| {
                if a.next > now {
                    return true;
                }
                fired.push(name.clone());
                match a.every {
                    Some(d) => {
                        // 오래 멈춰 있었어도 한 번만 울리고 다음 때를 지금 뒤로
                        while a.next <= now {
                            a.next += d;
                        }
                        true
                    }
                    None => false,
                }
            });
            fired.sort();
            due.extend(fired.into_iter().map(|n| (id.clone(), n)));
        }
        let mut out = vec![];
        for (id, name) in due {
            out.extend(self.dispatch(&id, &Event::Alarm(name), world).into_iter().map(|r| (id.clone(), r)));
        }
        out
    }

    pub fn ui(&self, id: &str) -> Option<ExtUi> {
        self.find(id).map(|i| self.exts[i].st.borrow().ui.clone())
    }

    /// 오류가 쌓여 꺼진 확장 (id, 마지막 오류)
    pub fn take_faults(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.faults)
    }

    /// 바뀐 저장소 (id, 전체 값)
    pub fn take_dirty(&mut self) -> Vec<(String, Value)> {
        self.exts
            .iter()
            .filter_map(|e| {
                let mut st = e.st.borrow_mut();
                if !st.data_dirty {
                    return None;
                }
                st.data_dirty = false;
                Some((st.id.clone(), Value::Object(st.data.clone())))
            })
            .collect()
    }

    /// 이 글자(Ctrl+Shift+글자)를 잡은 확장과 단축키 id
    pub fn key_owner(&self, c: char) -> Option<(String, String)> {
        self.keys.borrow().get(&c.to_ascii_uppercase()).cloned()
    }

    /// 확장이 쓰는 메모리 (바이트)
    pub fn memory(&self, id: &str) -> usize {
        self.find(id).map(|i| self.exts[i].rt.memory_usage().malloc_size.max(0) as usize).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn spec(id: &str, perms: &[&str], code: &str) -> Spec {
        Spec {
            id: id.into(),
            name: format!("{id} 확장"),
            code: code.into(),
            perms: perms.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn tab(id: u64, url: &str) -> TabInfo {
        TabInfo { id, url: url.into(), title: "제목".into(), space: "기본".into(), active: true }
    }

    #[test]
    fn tab_events_need_tabs_read() {
        let mut h = Host::new();
        // 탭을 읽을 권한 없이 사건으로 주소를 엿보려는 확장
        h.load(
            spec("spy", &["storage"], "eve.on('tabCreated', t => eve.storage.set('seen', t.url)); eve.on('tabUpdated', t => eve.storage.set('seen', t.url));"),
            Value::Null,
        )
        .unwrap();
        h.broadcast(&Event::TabCreated(tab(1, "https://secret.test/")), &world());
        h.broadcast(&Event::TabUpdated(tab(1, "https://secret.test/")), &world());
        let dirty = h.take_dirty();
        assert!(dirty.iter().all(|(_, v)| v.get("seen").is_none()), "{dirty:?}");
        // 권한이 있으면 받는다
        h.load(
            spec("ok", &["storage", "tabs.read"], "eve.on('tabCreated', t => eve.storage.set('seen', t.url));"),
            Value::Null,
        )
        .unwrap();
        h.broadcast(&Event::TabCreated(tab(1, "https://a.test/")), &world());
        assert!(h.take_dirty().iter().any(|(id, v)| id == "ok" && v["seen"] == "https://a.test/"));
    }

    fn world() -> World {
        World {
            tabs: vec![tab(1, "https://a.test/")],
            spaces: vec!["기본".into(), "일".into()],
            current_space: "기본".into(),
        }
    }

    #[test]
    fn start_runs_and_declares_ui() {
        let mut h = Host::new();
        h.load(
            spec("a", &["ui"], "eve.on('start', () => { eve.ui.button({title:'메모', icon:'note'}); eve.commands.add('new','새 메모'); eve.ui.panel([{text:'안녕'},{button:'b', label:'눌러'}]); })"),
            json!({}),
        )
        .unwrap();
        let ui = h.ui("a").unwrap();
        assert_eq!(ui.button, Some(("메모".into(), "note".into())));
        assert_eq!(ui.commands, vec![("new".into(), "새 메모".into())]);
        assert_eq!(ui.panel, vec![Node::Text("안녕".into()), Node::Button { id: "b".into(), label: "눌러".into() }]);
        assert_eq!(h.ids(), vec!["a".to_string()]);
    }

    #[test]
    fn events_reach_listeners_and_make_requests() {
        let mut h = Host::new();
        h.load(
            spec("a", &["tabs.read", "tabs.write"], "eve.on('tabCreated', t => { if (t.url.includes('a.test')) eve.tabs.open('https://b.test/', {background: true, space: '일'}); eve.tabs.move(t.id, '일'); })"),
            json!({}),
        )
        .unwrap();
        let r = h.dispatch("a", &Event::TabCreated(tab(1, "https://a.test/")), &world());
        assert_eq!(
            r,
            vec![
                Request::Open { url: "https://b.test/".into(), background: true, space: Some("일".into()) },
                Request::Move { tab: 1, space: "일".into() }
            ]
        );
        // 듣지 않는 사건은 아무것도 내지 않는다
        assert!(h.dispatch("a", &Event::TabClosed(1), &world()).is_empty());
        let mut w = world();
        w.tabs.push(tab(2, "https://a.test/x"));
        let all = h.broadcast(&Event::TabCreated(tab(2, "https://a.test/x")), &w);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|(id, _)| id == "a"));
    }

    #[test]
    fn async_handlers_finish() {
        let mut h = Host::new();
        h.load(
            spec("a", &["tabs.read", "notify"], "eve.on('command', async c => { await Promise.resolve(); await null; eve.notify('탭 ' + eve.tabs.list().length + '개, ' + c.id); })"),
            json!({}),
        )
        .unwrap();
        assert_eq!(h.dispatch("a", &Event::Command("x".into()), &world()), vec![Request::Notify("탭 1개, x".into())]);
    }

    #[test]
    fn missing_permission_throws() {
        let mut h = Host::new();
        h.load(
            spec("a", &["notify"], "eve.on('button', () => { try { eve.tabs.open('https://b.test/'); } catch (e) { eve.notify(String(e.message)); } })"),
            json!({}),
        )
        .unwrap();
        assert_eq!(h.dispatch("a", &Event::Button, &world()), vec![Request::Notify("권한 없음: tabs.write".into())]);
    }

    #[test]
    fn endless_loop_is_cut_and_third_strike_disables() {
        let mut h = Host::new();
        h.load(spec("a", &[], "eve.on('button', () => { while (true) {} })"), json!({})).unwrap();
        h.load(spec("b", &["notify"], "eve.on('button', () => eve.notify('살아 있음'))"), json!({})).unwrap();
        for i in 0..3 {
            let t = Instant::now();
            assert!(h.dispatch("a", &Event::Button, &world()).is_empty());
            let took = t.elapsed();
            assert!(took >= Duration::from_millis(45) && took < Duration::from_millis(400), "{i}: {took:?}");
            if i < 2 {
                assert!(h.take_faults().is_empty());
            }
        }
        let f = h.take_faults();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].0, "a");
        assert_eq!(h.ids(), vec!["b".to_string()]);
        assert_eq!(h.dispatch("b", &Event::Button, &world()), vec![Request::Notify("살아 있음".into())]);
    }

    #[test]
    fn endless_promise_chain_is_cut() {
        let mut h = Host::new();
        h.load(
            spec("a", &[], "eve.on('button', () => { const f = () => Promise.resolve().then(f); f(); })"),
            json!({}),
        )
        .unwrap();
        let t = Instant::now();
        h.dispatch("a", &Event::Button, &world());
        assert!(t.elapsed() < Duration::from_millis(400));
    }

    #[test]
    fn memory_hog_is_cut() {
        let mut h = Host::new();
        h.load(
            spec(
                "a",
                &[],
                "eve.on('button', () => { const a = []; while (true) a.push('x'.repeat(10000) + a.length); })",
            ),
            json!({}),
        )
        .unwrap();
        h.load(spec("b", &["notify"], "eve.on('button', () => eve.notify('ok'))"), json!({})).unwrap();
        assert!(h.dispatch("a", &Event::Button, &world()).is_empty());
        assert!(h.memory("a") <= 9 << 20);
        assert_eq!(h.dispatch("b", &Event::Button, &world()), vec![Request::Notify("ok".into())]);
    }

    #[test]
    fn tab_open_rate_limited() {
        let mut h = Host::new();
        h.load(
            spec("a", &["tabs.write"], "eve.on('button', () => { for (let i = 0; i < 20; i++) { try { eve.tabs.open('https://b.test/' + i); } catch (e) {} } })"),
            json!({}),
        )
        .unwrap();
        assert_eq!(h.dispatch("a", &Event::Button, &world()).len(), 10);
        assert!(h.dispatch("a", &Event::Button, &world()).is_empty());
    }

    #[test]
    fn keys_are_validated() {
        let mut h = Host::new();
        let code = "eve.on('start', () => { eve.keys.add('k', 'Ctrl+Shift+Y'); for (const c of ['Ctrl+Shift+T', 'Ctrl+Y']) { try { eve.keys.add('x', c); throw new Error('들어감 ' + c); } catch (e) { if (e.message.startsWith('들어감')) throw e; } } })";
        h.load(spec("a", &["keys"], code), json!({})).unwrap();
        assert_eq!(h.key_owner('Y'), Some(("a".into(), "k".into())));
        assert_eq!(h.ui("a").unwrap().keys, vec![("k".into(), 'Y')]);
        // 다른 확장이 같은 키를 잡으면 오류 (load는 start 오류를 돌려준다)
        let e = h.load(spec("b", &["keys"], "eve.on('start', () => eve.keys.add('k', 'Ctrl+Shift+Y'))"), json!({}));
        assert!(e.is_err(), "{e:?}");
        assert_eq!(h.key_owner('Y'), Some(("a".into(), "k".into())));
        assert_eq!(h.key_owner('Q'), None);
    }

    #[test]
    fn panel_nodes_are_clamped() {
        let mut h = Host::new();
        let code = "eve.on('start', () => { const n = [{text: {}}, {text: 'x'.repeat(300)}, {weird: 1}]; for (let i = 0; i < 1000; i++) n.push({item: 'i' + i, label: 'L'}); eve.ui.panel(n); })";
        h.load(spec("a", &["ui"], code), json!({})).unwrap();
        let p = &h.ui("a").unwrap().panel;
        assert_eq!(p.len(), MAX_NODES);
        assert_eq!(p[0], Node::Text("x".repeat(MAX_TEXT)));
        assert_eq!(p[1], Node::Item { id: "i0".into(), label: "L".into(), detail: String::new() });
    }

    #[test]
    fn storage_round_trips_and_caps() {
        let mut h = Host::new();
        let code = "eve.on('button', () => { eve.storage.set('n', (eve.storage.get('n') || 0) + 1); eve.storage.remove('gone'); try { eve.storage.set('big', 'x'.repeat(1100000)); } catch (e) { eve.notify(e.message); } })";
        h.load(spec("a", &["storage", "notify"], code), json!({ "n": 4, "gone": true })).unwrap();
        assert!(h.take_dirty().is_empty());
        let r = h.dispatch("a", &Event::Button, &world());
        assert!(matches!(&r[..], [Request::Notify(m)] if m.contains("1 MB")), "{r:?}");
        assert_eq!(h.take_dirty(), vec![("a".to_string(), json!({ "n": 5 }))]);
        assert!(h.take_dirty().is_empty());
        // 한 번에는 한도 안이어도 합치면 넘는 쓰기
        let code = "eve.on('button', () => { eve.storage.set('a', 'x'.repeat(600000)); try { eve.storage.set('b', 'y'.repeat(600000)); } catch (e) { eve.notify(e.message); } eve.storage.set('a', 'small'); eve.storage.set('b', 'y'.repeat(600000)); })";
        h.load(spec("c", &["storage", "notify"], code), json!({})).unwrap();
        let r = h.dispatch("c", &Event::Button, &world());
        assert_eq!(r, vec![Request::Notify("저장소가 1 MB를 넘습니다".into())]);
        let d = h.take_dirty();
        assert_eq!(d[0].1["a"], json!("small"));
    }

    #[test]
    fn alarms_fire_on_tick() {
        let mut h = Host::new();
        let t0 = Instant::now();
        h.load(
            spec("a", &["alarms", "notify"], "eve.on('start', () => { eve.alarms.every('a', 1); eve.alarms.once('b', 0.1); }); eve.on('alarm', a => eve.notify(a.name))"),
            json!({}),
        )
        .unwrap();
        assert!(h.tick(t0 + Duration::from_secs(59), &world()).is_empty());
        let r = h.tick(t0 + Duration::from_secs(61), &world());
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(r.contains(&("a".into(), Request::Notify("a".into()))));
        assert!(r.contains(&("a".into(), Request::Notify("b".into()))));
        // once는 한 번만, every는 다음 분에 다시
        assert!(h.tick(t0 + Duration::from_secs(62), &world()).is_empty());
        assert_eq!(h.tick(t0 + Duration::from_secs(122), &world()), vec![("a".into(), Request::Notify("a".into()))]);
    }

    #[test]
    fn unload_removes_everything() {
        let mut h = Host::new();
        h.load(
            spec("a", &["ui", "keys", "alarms", "notify"], "eve.on('start', () => { eve.ui.button({title:'t'}); eve.keys.add('k','Ctrl+Shift+Y'); eve.alarms.every('x', 1); }); eve.on('alarm', () => eve.notify('!'))"),
            json!({}),
        )
        .unwrap();
        h.unload("a");
        assert!(h.ui("a").is_none());
        assert_eq!(h.key_owner('Y'), None);
        assert!(h.tick(Instant::now() + Duration::from_secs(120), &world()).is_empty());
        assert!(h.ids().is_empty());
        // 다시 올리면 같은 키를 잡을 수 있다
        h.load(spec("a", &["keys"], "eve.on('start', () => eve.keys.add('k','Ctrl+Shift+Y'))"), json!({})).unwrap();
        assert_eq!(h.key_owner('Y'), Some(("a".into(), "k".into())));
    }

    #[test]
    fn syntax_error_fails_load() {
        let mut h = Host::new();
        assert!(h.load(spec("a", &[], "eve.on('start', () => {"), json!({})).is_err());
        assert!(h.ids().is_empty());
        assert!(h.load(spec("b", &["nope"], ""), json!({})).is_err());
    }

    #[test]
    fn ten_extensions_stay_small() {
        let mut h = Host::new();
        for i in 0..10 {
            let id = format!("e{i}");
            h.load(
                spec(&id, &["ui", "tabs.read"], "eve.on('start', () => { eve.ui.button({title:'x'}); eve.ui.panel(eve.tabs.list().map(t => ({item: String(t.id), label: t.title}))); })"),
                json!({}),
            )
            .unwrap();
        }
        for i in 0..10 {
            let m = h.memory(&format!("e{i}"));
            assert!(m > 0 && m < 2 << 20, "e{i}: {m}");
        }
    }
}
