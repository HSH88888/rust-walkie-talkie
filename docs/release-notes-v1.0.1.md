## 📻 순수 러스트 워키토키 v1.0.1 — 실행 즉시 닫히던 크래시 수정

v1.0.0을 설치하면 **켜자마자(런처에서 누르는 순간) 앱이 닫히던 문제**를 고쳤습니다.
구조와 기능은 v1.0.0 그대로이고, 시작 경로만 고쳤습니다.

### APK 2종 (한 폰에 같이 설치 가능)

| 파일 | 앱 이름 | applicationId | 버전 | 크기 |
|---|---|---|---|---|
| `WalkieServer-v1.0.1.apk` | 무전기 서버 | `com.hsh.walkie.server` | 1.0.1 (2) | 271,052 B |
| `WalkieClient-v1.0.1.apk` | 무전기 접속 | `com.hsh.walkie.client` | 1.0.1 (2) | 271,052 B |

- minSdk 26 / targetSdk 34, arm64-v8a
- v1.0.0과 **같은 키**로 서명했습니다 (`CN=Walkie Talkie`, SHA-256 `22b293d833778d2c1065f78e113caca2899d727815e2a7fa78fd553b75690b0a`).
  그래서 v1.0.0 위에 덮어 설치됩니다.

### 고친 것

1. **켜자마자 크래시 (핵심)** — `MainActivity`에 `System.loadLibrary("walkie")`를 넣었습니다.
   `NativeActivity`는 내부 C++ 로더가 `libwalkie.so`를 `dlopen`만 하고 ART의 클래스로더에는
   등록하지 않습니다. 그래서 `onCreate()`가 곧바로 부르는 `nativeMic(1)` / `nativeSetIps()`가
   `UnsatisfiedLinkError`로 터져 앱이 즉시 닫혔습니다. Java 쪽에서 먼저 로드해 바인딩을 보장합니다.
2. **AAudio 콜백 패닉 방지** — 기기가 `MAX_MONO`(4096)보다 큰 프레임을 한 번에 넘겨도
   출력/입력 콜백이 슬라이스 범위를 넘어 패닉하지 않도록 프레임 수를 잘라 씁니다.
3. **화면 창 락 동기화** — 그리기 스레드의 `draw()`와 메인 스레드의 `on_window_destroyed()`가
   같은 `ANativeWindow`를 동시에 만져 서피스가 해제된 뒤 그리다 죽는 경합을 `Mutex`로 막았습니다.
   (창이 내려간 뒤에는 그리기를 건너뜁니다.)

### 그대로인 것

- ADPCM · TCP 7788 프레임 · AAudio · 소프트웨어 UI · 런처 아이콘 모두 v1.0.0과 같습니다.
- 테스트 40개 전부 통과 (ADPCM 왕복, 프레임 경계, room.txt 파싱, 락프리 링, 실제 TCP 호출→수락→오디오→종료, BUSY 거절, PTT 게이팅).

### 설치

v1.0.0이 깔려 있으면 그 위에 설치하면 됩니다(같은 서명 키). 처음이면 서버 폰에 `무전기 서버`,
상대 폰에 `무전기 접속`을 설치하고, 공유기에서 TCP 7788을 서버 폰으로 포워딩한 뒤
`room.txt`에 서버 공인 IP:7788을 적으면 됩니다. 자세한 사용법은 v1.0.0 릴리스 노트와 README를 보세요.
