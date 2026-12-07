# 유지보수 규칙 (초안, 사용자 확정 전)

## 구조
- Cargo 워크스페이스. 의존 방향은 한쪽으로만: `domain` ← `lcu`, `data` ← `app-core` ← (이후) `src-tauri`.
- `domain`: 순수 타입과 로직(챔피언, 룬 페이지, 아이템 세트, 챔선 세션). I/O·async·네트워크 의존 금지.
- `lcu`: LCU 연결(프로세스/lockfile 파싱, REST, 웹소켓). 외부 입출력은 trait 뒤에 둔다.
- `data`: 티어 데이터 가져오기. `TierSource` trait로 추상화해 출처(deeplol API 등)를 바꿀 수 있게 한다.
- `app-core`: 위 조각을 묶는 유스케이스. UI/Tauri를 모른다.
- UI(이후): 창 크기에 반응하는 레이아웃(고정 px 금지, 최소 폭 기준 브레이크포인트). Rust는 커맨드·이벤트로만 UI와 통신.

## 코드
- `unsafe` 금지(`#![forbid(unsafe_code)]`). `unwrap/expect/panic`은 테스트에서만.
- 라이브러리 크레이트 에러는 `thiserror`, 앱 경계에서만 `anyhow`.
- 비밀값(LCU 토큰 등)은 로그·에러 메시지에 넣지 않는다. 타입으로 감싸 Debug를 가린다.
- 공개 함수는 작게, 한 가지 일. 파일 400줄 넘으면 분리.
- 네트워크 없이 도는 단위 테스트가 기본. 외부 호출은 trait 목(mock)으로 대체.

## 품질 게이트 (커밋 전)
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` 모두 통과.

## Riot 정책 (사용자 지시, 2026-12-05)
- 허용: Riot 공식 API·LCU에서 데이터 읽기, 게임 전 공개 정적 데이터 표시, LCU로 룬·아이템 세트 적용, 전적 기록·실력 향상, 중요한 판단 강조와 선택지 제시(판단 대신 내리기 금지), 뱅가드와 정상 작동.
- 금지: 자동 입력·봇·대신 플레이, 숨긴 정보 노출(랭크 챔선 숨긴 닉네임 등), 줌 핵·궁극기 전체 알림, 적 궁극기·스펠 타이머(수동 입력도), 스킨 핵, 게임·클라이언트·로딩 화면 광고, MMR·Elo 계산기, 게임 메모리 읽기·DLL 주입.
- 애매하면 구현하지 않고 먼저 묻는다.
