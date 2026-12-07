# PoroL 업데이트 키트

`updater-kit/`과 `release.ps1`을 PoroL 프로젝트 루트에 복사합니다. Rust 1.89 이상이 필요합니다. PoroL의 `Cargo.toml`에 경로 의존성을 추가합니다.

```toml
[dependencies]
poro_update = { path = "updater-kit" }
```

최초 설치 시 릴리스 ZIP을 쓰기 가능한 폴더에 풀고, 같은 폴더에 있는 `PoroL.exe`와 `poro-updater.exe`를 함께 유지합니다.

새로고침이나 업데이트 버튼의 백그라운드 작업에서 확인을 호출합니다. 오류도 표시하려면 `check` 대신 `try_check`를 사용합니다.

```rust
let update = poro_update::check(env!("CARGO_PKG_VERSION"));
```

업데이트가 있으면 `UpdateInfo.notes`를 표시할 수 있습니다. 사용자가 설치를 선택하면 아래 코드를 호출합니다. `info`는 확인에서 받은 `UpdateInfo`입니다. 앱에 종료 처리가 있다면 `exit(0)` 대신 기존의 정상 종료 루틴을 호출합니다.

```rust
poro_update::download_and_stage(&info)?.apply_and_restart()?;
std::process::exit(0);
```

헬퍼는 최대 60초 동안 PoroL 종료를 기다린 뒤 두 실행 파일을 교체하고 원래 인자로 재실행합니다. 교체나 실행 파일 시작에 실패하면 이전 파일을 복원하고 이전 PoroL의 실행을 시도합니다. 오류 기록과 실행 중 삭제되지 않은 헬퍼 사본은 종료 후 `%TEMP%\PoroL-update-*`에서 확인할 수 있습니다.

## 릴리스

Windows PowerShell 5.1에서 프로젝트 루트 패키지의 버전과 `-Version`을 맞춰 실행합니다. Cargo 바이너리 이름이 `PoroL`과 다르면 `-BinName`으로 지정합니다.

```powershell
.\release.ps1 -ProjectPath . -Version 1.0.0 -Notes '변경 내용'
.\release.ps1 -ProjectPath . -Version 1.0.0 -Publish -WhatIf
.\release.ps1 -ProjectPath . -Version 1.0.0 -Notes '변경 내용' -Publish
```

첫 명령은 `dist\`에 ZIP과 `latest.json`을 만듭니다. 두 번째는 로컬 빌드와 게시 계획을 출력합니다. 마지막 명령은 피드가 있는 Windows 호스트에서 실행하며 WSL의 `Ubuntu`에 게시하고 HTTPS로 JSON과 ZIP 해시를 검증합니다. 게시된 버전은 재사용할 수 없습니다.
