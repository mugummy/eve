//! 다운로드 목록: 엔진의 다운로드 소식을 쌓고, 끝난 것은 프로필 폴더 `downloads.txt`에 기록한다 (계획 4).

use std::path::PathBuf;

use eve_engine::{DownloadState, PageId};

/// 기록에 남기는 최대 항목 수
const KEEP: usize = 100;

/// 실행·설치·스크립트 파일: 패널에서 바로 열지 않고 안내 줄을 보인다
const RISKY: [&str; 18] = [
    "exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "js", "jar", "apk", "dmg", "pkg", "app", "sh", "deb",
    "rpm", "appimage",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Paused,
    Done,
    Canceled,
    Failed,
    /// 지난 실행에서 받는 중이었다 (Eve를 끄면 끊긴다)
    Interrupted,
}

impl Status {
    fn code(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Paused => "paused",
            Status::Done => "done",
            Status::Canceled => "canceled",
            Status::Failed => "failed",
            Status::Interrupted => "interrupted",
        }
    }

    fn from_code(s: &str) -> Option<Status> {
        Some(match s {
            // 기록을 다시 읽을 때 받는 중이던 것은 끊긴 것이다
            "running" | "paused" | "interrupted" => Status::Interrupted,
            "done" => Status::Done,
            "canceled" => Status::Canceled,
            "failed" => Status::Failed,
            _ => return None,
        })
    }

    pub fn finished(self) -> bool {
        !matches!(self, Status::Running | Status::Paused)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// 엔진의 다운로드 번호 (받는 중일 때만)
    pub id: Option<u32>,
    /// 시작한 페이지 (다시 받기용, 이번 실행에서만)
    pub page: Option<PageId>,
    pub name: String,
    pub url: String,
    pub path: Option<PathBuf>,
    pub received: u64,
    pub total: Option<u64>,
    /// 초당 바이트
    pub speed: u64,
    pub status: Status,
    /// 끝난 때 (유닉스 초, 0이면 아직)
    pub finished: u64,
}

#[derive(Default, Debug)]
pub struct Downloads {
    /// 최근 것이 앞
    pub items: Vec<Item>,
    /// 이번 실행에서 다운로드가 있었는가 (버튼을 보일지)
    pub this_run: bool,
}

impl Downloads {
    /// 엔진 소식 하나를 반영한다. 끝 상태로 바뀐 때만 그 상태를 돌려준다 (알림·기록 저장용)
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        page: PageId,
        id: u32,
        name: String,
        url: String,
        received: u64,
        total: Option<u64>,
        speed: u64,
        state: DownloadState,
        now: u64,
    ) -> Option<Status> {
        self.this_run = true;
        let (status, path) = match state {
            DownloadState::InProgress => (Status::Running, None),
            DownloadState::Paused => (Status::Paused, None),
            DownloadState::Done(p) => (Status::Done, Some(p)),
            DownloadState::Canceled => (Status::Canceled, None),
            DownloadState::Failed => (Status::Failed, None),
        };
        let i = match self.items.iter().position(|it| it.id == Some(id)) {
            Some(i) => i,
            None => {
                self.items.insert(
                    0,
                    Item {
                        id: Some(id),
                        page: Some(page),
                        name: String::new(),
                        url: String::new(),
                        path: None,
                        received: 0,
                        total: None,
                        speed: 0,
                        status: Status::Running,
                        finished: 0,
                    },
                );
                0
            }
        };
        let it = &mut self.items[i];
        if !name.is_empty() {
            it.name = name;
        }
        if !url.is_empty() {
            it.url = url;
        }
        it.received = received;
        it.total = total.or(it.total);
        it.speed = if status == Status::Running { speed } else { 0 };
        let was = it.status;
        it.status = status;
        if path.is_some() {
            it.path = path;
        }
        if status.finished() {
            it.id = None;
            it.finished = now;
        }
        (status.finished() && !was.finished()).then_some(status)
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
        }
    }

    pub fn clear_finished(&mut self) {
        self.items.retain(|it| !it.status.finished());
    }

    pub fn running(&self) -> usize {
        self.items.iter().filter(|it| it.status == Status::Running).count()
    }

    /// 받는 중인 것 전체의 진행 (0..1). 크기를 모르는 것이 있거나 받는 것이 없으면 None
    pub fn progress(&self) -> Option<f32> {
        let mut got = 0u64;
        let mut all = 0u64;
        for it in self.items.iter().filter(|it| it.status == Status::Running) {
            all += it.total?;
            got += it.received;
        }
        (all > 0).then(|| (got as f64 / all as f64).clamp(0.0, 1.0) as f32)
    }

    /// 한 줄에 하나: `상태\t끝난때\t전체\t받은양\t이름\t경로\t주소`. 최근 100개
    pub fn to_text(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut out = String::new();
        for it in self.items.iter().take(KEEP) {
            let path = it.path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                it.status.code(),
                it.finished,
                it.total.map(|t| t.to_string()).unwrap_or_default(),
                it.received,
                clean(&it.name),
                clean(&path),
                clean(&it.url),
            ));
        }
        out
    }

    pub fn from_text(s: &str) -> Downloads {
        let items = s
            .lines()
            .filter_map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                if f.len() != 7 {
                    return None;
                }
                Some(Item {
                    id: None,
                    page: None,
                    status: Status::from_code(f[0])?,
                    finished: f[1].parse().ok()?,
                    total: f[2].parse().ok(),
                    received: f[3].parse().ok()?,
                    name: f[4].to_string(),
                    path: (!f[5].is_empty()).then(|| PathBuf::from(f[5])),
                    url: f[6].to_string(),
                    speed: 0,
                })
            })
            .take(KEEP)
            .collect();
        Downloads { items, this_run: false }
    }
}

/// 실행·설치·스크립트 파일인가 (확장자, 대소문자 무시)
pub fn risky(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => RISKY.contains(&ext.to_ascii_lowercase().as_str()),
        _ => false,
    }
}

/// 남은 시간 (초). 크기나 속도를 모르면 None
pub fn eta_secs(it: &Item) -> Option<u64> {
    let total = it.total?;
    if it.speed == 0 {
        return None;
    }
    Some(total.saturating_sub(it.received) / it.speed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(d: &mut Downloads, id: u32, received: u64) -> Option<Status> {
        d.apply(
            PageId(1),
            id,
            "a.zip".into(),
            "http://x/a.zip".into(),
            received,
            Some(1000),
            100,
            DownloadState::InProgress,
            10,
        )
    }

    #[test]
    fn apply_tracks_progress_and_finishes() {
        let mut d = Downloads::default();
        assert_eq!(running(&mut d, 3, 10), None);
        assert_eq!(running(&mut d, 3, 500), None);
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].received, 500);
        assert_eq!(d.items[0].status, Status::Running);
        assert!(d.this_run);
        let path = PathBuf::from("/dl/a.zip");
        let end = d.apply(
            PageId(1),
            3,
            "a.zip".into(),
            "http://x/a.zip".into(),
            1000,
            Some(1000),
            0,
            DownloadState::Done(path.clone()),
            20,
        );
        assert_eq!(end, Some(Status::Done));
        assert_eq!(d.items[0].status, Status::Done);
        assert_eq!(d.items[0].path, Some(path));
        assert_eq!(d.items[0].id, None);
        assert_eq!(d.items[0].finished, 20);
        // 끝난 뒤 같은 번호가 다시 와도 (엔진이 번호를 다시 쓰면) 새 항목이다
        running(&mut d, 3, 1);
        assert_eq!(d.items.len(), 2);
    }

    #[test]
    fn paused_and_canceled_map_to_their_status() {
        let mut d = Downloads::default();
        running(&mut d, 1, 10);
        d.apply(PageId(1), 1, "a.zip".into(), "u".into(), 10, Some(1000), 0, DownloadState::Paused, 11);
        assert_eq!(d.items[0].status, Status::Paused);
        assert_eq!(d.items[0].id, Some(1));
        let end = d.apply(PageId(1), 1, "a.zip".into(), "u".into(), 10, Some(1000), 0, DownloadState::Canceled, 12);
        assert_eq!(end, Some(Status::Canceled));
        let end = d.apply(PageId(1), 2, "b".into(), "u".into(), 0, None, 0, DownloadState::Failed, 13);
        assert_eq!(end, Some(Status::Failed));
    }

    #[test]
    fn new_download_goes_first() {
        let mut d = Downloads::default();
        running(&mut d, 1, 0);
        d.apply(PageId(1), 2, "b.zip".into(), "u".into(), 0, None, 0, DownloadState::InProgress, 10);
        assert_eq!(d.items[0].name, "b.zip");
        assert_eq!(d.running(), 2);
    }

    #[test]
    fn history_round_trips_finished_only_and_marks_running_interrupted() {
        let mut d = Downloads::default();
        d.apply(
            PageId(1),
            1,
            "done.pdf".into(),
            "http://x/done.pdf".into(),
            5,
            Some(5),
            0,
            DownloadState::Done("/dl/done.pdf".into()),
            100,
        );
        running(&mut d, 2, 50);
        d.apply(PageId(1), 4, "p.iso".into(), "u".into(), 9, None, 0, DownloadState::Paused, 101);
        let back = Downloads::from_text(&d.to_text());
        assert!(!back.this_run);
        assert_eq!(back.items.len(), 3);
        assert_eq!(back.items[2].name, "done.pdf");
        assert_eq!(back.items[2].status, Status::Done);
        assert_eq!(back.items[2].path, Some(PathBuf::from("/dl/done.pdf")));
        assert_eq!(back.items[2].url, "http://x/done.pdf");
        assert_eq!(back.items[2].total, Some(5));
        assert_eq!(back.items[2].finished, 100);
        assert!(back.items[..2].iter().all(|it| it.status == Status::Interrupted && it.id.is_none()));
        // 알 수 없는 줄은 건너뛴다
        assert_eq!(Downloads::from_text("쓰레기\n\n").items.len(), 0);
    }

    #[test]
    fn history_keeps_100_latest_and_survives_tabs_in_names() {
        let mut d = Downloads::default();
        for i in 0..130u32 {
            d.apply(
                PageId(1),
                i,
                format!("f{i}"),
                "u".into(),
                1,
                Some(1),
                0,
                DownloadState::Done(format!("/dl/f{i}").into()),
                i as u64,
            );
        }
        d.apply(
            PageId(1),
            999,
            "a\tb\nc.txt".into(),
            "u\tv".into(),
            1,
            Some(1),
            0,
            DownloadState::Done("/dl/a b c.txt".into()),
            999,
        );
        let back = Downloads::from_text(&d.to_text());
        assert_eq!(back.items.len(), 100);
        assert_eq!(back.items[0].name, "a b c.txt");
        assert_eq!(back.items[0].url, "u v");
        assert_eq!(back.items[99].name, "f31");
    }

    #[test]
    fn remove_and_clear_finished_keep_running_items() {
        let mut d = Downloads::default();
        d.apply(PageId(1), 1, "x".into(), "u".into(), 1, Some(1), 0, DownloadState::Done("/x".into()), 1);
        running(&mut d, 2, 5);
        d.apply(PageId(1), 3, "y".into(), "u".into(), 1, None, 0, DownloadState::Failed, 2);
        d.clear_finished();
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].status, Status::Running);
        d.remove(0);
        d.remove(5);
        assert!(d.items.is_empty());
    }

    #[test]
    fn risky_matches_case_insensitively() {
        assert!(risky("Setup.EXE"));
        assert!(risky("x.AppImage"));
        assert!(risky("run.sh"));
        assert!(!risky("a.tar.gz"));
        assert!(!risky("exe"));
        assert!(!risky("photo.jpg"));
    }

    #[test]
    fn eta_needs_total_and_speed() {
        let mut d = Downloads::default();
        running(&mut d, 1, 100);
        assert_eq!(eta_secs(&d.items[0]), Some(9));
        d.items[0].speed = 0;
        assert_eq!(eta_secs(&d.items[0]), None);
        d.items[0].speed = 100;
        d.items[0].total = None;
        assert_eq!(eta_secs(&d.items[0]), None);
    }

    #[test]
    fn progress_sums_running_items() {
        let mut d = Downloads::default();
        assert_eq!(d.progress(), None);
        running(&mut d, 1, 250);
        running(&mut d, 2, 750);
        assert_eq!(d.progress(), Some(0.5));
        d.apply(PageId(1), 3, "z".into(), "u".into(), 5, None, 0, DownloadState::InProgress, 1);
        // 크기를 모르는 것이 있으면 전체 진행도 모른다
        assert_eq!(d.progress(), None);
    }
}
