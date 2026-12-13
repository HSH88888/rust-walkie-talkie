## 📻 순수 러스트 워키토키 v1.0.0

집 와이파이의 폰 두 대로 통화하는 워키토키. **외부 크레이트 0개 · 외부 SDK 0개** —
ADPCM 코덱, TCP 프로토콜, AAudio 입출력, 화면 렌더러를 전부 Rust로 직접 구현했습니다.

### APK 2종 (한 폰에 같이 설치 가능)

| 파일 | 앱 이름 | applicationId | 크기 |
|---|---|---|---|
| `WalkieServer-v1.0.0.apk` | 무전기 서버 | `com.hsh.walkie.server` | 271,052 B |
| `WalkieClient-v1.0.0.apk` | 무전기 접속 | `com.hsh.walkie.client` | 266,956 B |

- minSdk 26 / targetSdk 34, arm64-v8a, v2·v3 서명(`CN=Walkie Talkie`, SHA-256 `22b293d833778d2c1065f78e113caca2899d727815e2a7fa78fd553b75690b0a`).

### 쓰는 법

1. 서버 폰에 `무전기 서버`, 상대 폰에 `무전기 접속`을 설치합니다.
2. 공유기에서 **TCP 7788 → 서버 폰 내부 IP:7788** 포트포워딩을 추가합니다.
3. `room.txt`에 서버의 **공인 IP:7788**을 적습니다(앱의 `GITHUB` 버튼으로 바로 편집 가능).
4. 접속자 앱을 열면 `room.txt`에서 주소를 읽어 자동 연결(`READY`)합니다.
5. `CALL` → 서버에서 `ANSWER` → 통화. 기본은 핸즈프리, `PTT`로 바꾸면 누르는 동안만 송신합니다.

### 이 버전에 들어간 것

- 16 kHz 16-bit mono ↔ IMA ADPCM 4-bit (20 ms = 320샘플 = 164바이트, 8,200 B/s)
- 단일 TCP 7788 프레임 프로토콜: `HELLO · RING · ACCEPT · REJECT · HANGUP · AUDIO · PING · PONG`
- AAudio 저지연 입력/출력 스트림 (마이크는 통화 중에만 켜짐)
- 440/880 Hz 호출음 + 진동, 핸즈프리/PTT 전환
- 내장 폰트 아틀라스로 그리는 소프트웨어 UI: 채널 다이얼, TX/RX 레벨, 상태·이벤트 로그, 숫자 키패드로 주소 직접 입력
- 서버 화면: LOCAL/PUBLIC IP, room.txt 주소 비교(`ROOM OK`/`NO PUBLIC IP`), `COPY IP`, `GITHUB`, `REFRESH`
- 런처 아이콘(서버 초록 / 접속자 파랑)
- 테스트 40개 통과: ADPCM 왕복 SNR, 프레임 경계, room.txt 파싱, 락프리 링, 실제 TCP 호출→수락→오디오→종료, BUSY 거절, PTT 게이팅

### 알려진 제약

- IPv4만 지원합니다(room.txt/키패드 모두 `IP:PORT`).
- 공인 IP가 바뀌면 `room.txt`를 다시 고쳐야 합니다(공유기 DDNS 사용 권장).
- 앱이 백그라운드로 내려가면 마이크/스피커를 멈추고, 20초 무응답이면 링크를 닫습니다.
