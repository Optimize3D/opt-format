# OPT · 대규모 점군을 위한 공간 색인 포맷

[실행 파일](https://github.com/Optimize3D/opt-format/releases/latest) · [형식 명세](FORMAT.ko.md) · [실측 비교](benchmarks/README.md)

**국립목포해양대학교 OPTLab**이 개발한 **Optimize3D 솔루션**은 대용량 점군을 빠르게 가시화하기 위해 OPT를 사용합니다. 연구실은 3차원 계측, 점군 데이터 보존과 실시간 공간 가시화를 연구합니다. [기술 문의와 공동 검증](https://github.com/Optimize3D/opt-format/issues)

## 화면에 필요한 점을 먼저 읽는 구조

1. 파일 끝의 색인에서 공간 경계와 블록 위치를 확인합니다.
2. 대형 파일은 공간에 고르게 분산된 개요 블록부터 읽어 전체 형상을 표시합니다.
3. 확대하거나 회전하면 현재 시야에 겹치는 블록을 추가로 읽습니다. 원래 점과 순서는 그대로 복원됩니다.

**범용 점군**은 드론 사진측량·차량 매핑·레이저 스캔 등에서 얻은 좌표, 색상과 사용자 속성을 지원하는 바이너리 PLY에 담아 OPT 1.2로 저장합니다. **원본 측정점 추적**이 필요한 경우 원래 거리와 격자 주소 등을 OPT 1.3 API에 제공합니다. 1.3의 첫 프로파일은 RTC360과 RTC700입니다. 일반 PLY를 열어 1.3의 거리와 측점 정보를 추정하지 않습니다.

## 예제 열기

[릴리스](https://github.com/Optimize3D/opt-format/releases/tag/v1.3.0)에서 운영체제에 맞는 CLI와 `rtc360-campus.opt`를 같은 폴더에 둡니다. Windows PowerShell은 아래 명령의 `./opt`를 `.\\opt.exe`로 바꾸세요.

```sh
./opt info rtc360-campus.opt
./opt verify rtc360-campus.opt
./opt query rtc360-campus.opt 1.4 -1.9 -1.15 1.8 -1.45 -0.91
./opt decode rtc360-campus.opt campus.ply
```

전수 검사 결과는 116,173점, 영역 안은 42점입니다. 조회 결과에서 측점 번호·격자 행과 열·필터 전 유효 순번과 거리 비트를 확인하세요. 정합 좌표는 PLY의 XYZ로 복원됩니다. 원래의 거리와 각도 모델을 다시 사용하려면 OPT를 보관하세요.

## 저장·표시 성능

### 공개 샘플 파일 크기

두 샘플에서 점 순서와 좌표 정밀도를 유지했습니다. 조형물의 XYZ·RGB만 저장하면 OPT 1.2는 바이너리 PLY보다 **22.5%** 작았습니다. OPT 1.3은 스캐너의 거리와 각도 모델을 활용하므로 일반 XYZ·RGB 입력으로는 이 결과를 재현할 수 없습니다.

| 형식 | 저장 속성 | 조형물 104,122,964점 · MB | 소형 116,173점 · MB |
|---|---|---:|---:|
| PLY · binary | XYZ + RGB | 2,811.32 | 3.137 |
| E57 | XYZ + RGB | 2,823.17 | 3.153 |
| OPT 1.2 | XYZ + RGB | 2,177.93 | 3.093 |
| PLY · binary | 측정 속성 포함 | 4,060.80 | 4.531 |
| OPT 1.2 | 측정 속성 포함 | 2,094.57 | 3.019 |
| OPT 1.3 | 측정 속성 + 거리·각도 모델 | 288.78 | 0.141 |

1 MB는 1,000,000바이트입니다. E57과 PLY의 XYZ는 64비트 실수, RGB는 채널당 8비트입니다. E57을 다시 읽어 두 샘플의 모든 좌표와 색이 원본과 일치함을 확인했습니다. 측정 속성에는 인텐시티, 측점 번호, 행·열, 플래그가 포함됩니다. [파일별 바이트 수와 재현 절차](benchmarks/README.md#public-file-sizes)

### 갤럭시 탭 S7 별도 실측

| 갤럭시 탭 S7 · 같은 측정점 | OPT 1.2 | OPT 1.3 |
|---|---:|---:|
| 파일 크기 | 2,318.16 MB | 288.40 MB |
| 저장·검사 | 43.78초 | 32.92초 |
| 첫 표시 | 273.87 ms | 136.31 ms |
| 확대 후 상세 표시 | 541.24 ms | 249.80 ms |
| 뷰어 최대 메모리 | 462.81 MiB | 491.50 MiB |

같은 104,122,964점으로 저장·검사 3회와 화면 동작 4회를 측정한 중앙값입니다. [실측표와 원자료](benchmarks/README.md)에서 LAZ 저장 조건, 기기 메모리와 궤도 회전 결과를 확인하세요.

## 150억 점 이상을 다루는 방법

[국립목포해양대 캠퍼스 조형물](samples/README.md)의 실측 104,122,964점을 3,179개 블록으로 분할했습니다. [대규모 색인 예제](examples/scale.rs)는 이 파일을 150곳에 배치해 15,618,444,600개 논리 주소를 다룹니다. 120개 시점에서 읽을 블록을 고르는 CPU 시간은 중앙값 0.447ms입니다. 마지막 시점에서는 31개 블록에서 실제 989,514점을 80.72ms에 복원했습니다. 동일 실측본을 반복한 시험으로 GPU 렌더링과 전체 장면 FPS는 측정 범위에서 제외했습니다.

## 개발자 자료

안정판 Rust 64비트와 C 컴파일러를 설치한 뒤 저장소 최상위에서 실행하세요.

```sh
cargo build --locked --release
cargo test --locked --release
python3 examples/read.py target/release/opt
cargo run --locked --release --example repack -- target/roundtrip.opt
```

- [1.3 생성 예제](examples/registered.rs)와 [부분 조회 예제](examples/read.py)
- [형식 변경 이력과 호환 정책](VERSIONS.md) · [연구 인용](CITATION.cff)
- 코드·기술문서 [Apache 2.0](LICENSE) · [측정 자료 사용 조건](samples/README.md#use-and-attribution)
