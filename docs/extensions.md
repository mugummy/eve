# 확장 API

Eve 확장은 두 부분으로 되어 있습니다. 둘 중 하나만 있어도 됩니다.

| 부분 | 어디서 도나 | 할 수 있는 것 |
|---|---|---|
| 페이지 코드 (`js`, `css`) | 주소가 `matches`에 맞는 페이지 안 | 그 페이지의 모양과 동작을 바꿈 |
| 브라우저 코드 (`background`) | Eve 안의 작은 JavaScript 엔진 (QuickJS) | 탭·공간·버튼·패널·명령·단축키·알림·예약·저장 |

확장은 보통 AI 패널의 "확장" 탭에서 말로 설명해 만듭니다. 설치 화면에서 권한과 두 코드를 확인한 뒤 설치하세요.
설치한 확장은 프로필의 `extensions.json`에 있습니다.

## 브라우저 코드가 닿을 수 없는 것

브라우저 코드에는 DOM·`fetch`·네트워크·쿠키·비밀번호·방문 기록이 없습니다. 아래 `eve` 객체만 쓸 수 있습니다.
쓰는 기능의 권한을 `perms`에 선언해야 하고, 선언하지 않은 기능을 부르면 오류가 납니다.

## 권한

| 권한 | 설치 화면 설명 | 주의 |
|---|---|---|
| `tabs.read` | 열린 탭의 주소와 제목을 읽음 | 주의 |
| `tabs.write` | 탭을 열고 닫고 옮김 | 주의 |
| `ui` | 버튼·패널·팔레트 명령 | |
| `keys` | 단축키 | |
| `notify` | 알림 표시 | |
| `alarms` | 예약 실행 | |
| `storage` | 자기 설정 저장 | |

## 사건

`eve.on(이름, 함수)`로 듣습니다. 함수는 `async`여도 됩니다.

| 이름 | 받는 값 | 언제 |
|---|---|---|
| `start` | `{}` | 확장을 올릴 때 한 번. 버튼·패널·명령·단축키·예약은 여기서 선언합니다 |
| `tabCreated` | 탭 | 탭이 열렸을 때 |
| `tabUpdated` | 탭 | 페이지를 다 불러왔을 때 |
| `tabClosed` | `{id}` | 탭이 닫혔을 때 |
| `button` | `{}` | 확장 메뉴에서 이 확장을 열었을 때 |
| `command` | `{id}` | 팔레트 명령을 골랐을 때 |
| `key` | `{id}` | 단축키를 눌렀을 때 |
| `ui` | `{id, value}` | 패널을 조작했을 때 (스위치는 `'true'`/`'false'`, 입력칸은 Enter를 누른 글) |
| `alarm` | `{name}` | 예약한 시각이 됐을 때 |

탭은 `{id, url, title, space, active}`입니다. 탭 사건 세 가지(`tabCreated`·`tabUpdated`·`tabClosed`)는 `tabs.read` 권한이 있는 확장에만 갑니다. `start`에서는 아직 탭 목록이 비어 있고, 이때 낸 탭 요청은 무시됩니다.

## 함수

| 함수 | 권한 | 설명 |
|---|---|---|
| `eve.tabs.list()` | `tabs.read` | 모든 공간의 탭 |
| `eve.tabs.active()` | `tabs.read` | 지금 탭 또는 `null` |
| `eve.spaces.list()` | `tabs.read` | `[{name, current}]` |
| `eve.tabs.open(url, {background, space})` | `tabs.write` | http·https 주소만. 분당 10번까지 |
| `eve.tabs.close(id)` · `activate(id)` · `move(id, 공간 이름)` · `mute(id, on)` | `tabs.write` | 지금 공간의 마지막 탭은 닫거나 옮기지 않습니다 |
| `eve.ui.button({title, icon})` | `ui` | 아이콘: puzzle star bolt list clock note tabs moon search |
| `eve.ui.panel(노드 목록)` | `ui` | 패널 내용을 바꿉니다 (아래 노드) |
| `eve.commands.add(id, 이름)` | `ui` | 팔레트 명령 (최대 20개) |
| `eve.keys.add(id, 'Ctrl+Shift+Y')` | `keys` | Ctrl(⌘)+Shift+글자·숫자. D F J K L R T W는 브라우저가 씁니다 |
| `eve.notify(글)` | `notify` | 짧은 알림. 분당 5번까지 |
| `eve.alarms.every(이름, 분)` · `once(이름, 분)` · `clear(이름)` | `alarms` | 최소 1분 |
| `eve.storage.get(키)` · `set(키, 값)` · `remove(키)` | `storage` | JSON 값, 모두 합쳐 1 MB |
| `console.log(...)` | | 디버깅용. 환경 변수 `EVE_EXT_LOG`를 켜고 실행하면 터미널에 나옵니다 |

## 패널 노드

`eve.ui.panel([...])`에 넘기는 것. 최대 50개, 글은 200자에서 자릅니다.

| 노드 | 모양 |
|---|---|
| `{text}` | 글 (줄바꿈) |
| `{button: id, label}` | 버튼 → `ui` 사건 `{id}` |
| `{toggle: id, label, on}` | 스위치 → `ui` 사건 `{id, value: 'true'/'false'}` |
| `{input: id, placeholder, value}` | 입력칸 → Enter를 누르면 `ui` 사건 `{id, value}` |
| `{item: id, label, detail}` | 항목 (제목 + 작은 설명) → `ui` 사건 `{id}` |

상태가 바뀌면 `eve.ui.panel`을 다시 불러 패널을 새로 그리세요.

## 한도

- 사건 하나는 50 ms 안에 끝나야 합니다 (끝나지 않은 Promise도 그때 끊습니다)
- 확장마다 메모리 8 MB
- 세 번 연속 실패(오류·시간 초과)하면 확장을 끄고 알립니다. AI 패널의 확장 목록에서 다시 켤 수 있습니다
- 저장소는 `<프로필>/ext-data/<id>.json`. 확장을 지우면 함께 지웁니다

## 예

```js
// 권한: ui, tabs.read, tabs.write
eve.on('start', () => {
  eve.ui.button({ title: '탭 정리', icon: 'tabs' });
  eve.ui.panel([{ text: '같은 주소의 탭을 닫습니다' }, { button: 'dedupe', label: '중복 탭 닫기' }]);
  eve.commands.add('dedupe', '중복 탭 닫기');
});

function dedupe() {
  const seen = new Set();
  for (const t of eve.tabs.list()) {
    if (seen.has(t.url)) eve.tabs.close(t.id);
    else seen.add(t.url);
  }
}
eve.on('ui', (e) => { if (e.id === 'dedupe') dedupe(); });
eve.on('command', (e) => { if (e.id === 'dedupe') dedupe(); });
```
