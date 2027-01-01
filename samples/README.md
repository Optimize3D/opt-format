# 국립목포해양대 캠퍼스 조형물

**Mokpo National Maritime University campus, Republic of Korea**
Leica RTC360 · six registered stations · metres · OPT 1.3 mode 8

| Sample | Returns | Size (bytes) | Coverage |
|---|---:|---:|---|
| [국립목포해양대 캠퍼스 조형물](https://github.com/Optimize3D/opt-format/releases/download/v1.3.0/RTC360-campus-surface.opt) | 104,122,964 | 288,777,881 | All six registered stations. Plaza, sculpture, posts and rails. |
| [Quick vector](rtc360-campus.opt) | 116,173 | [Manifest](rtc360-campus.json) | Small region from one station in the same registered frame. Greyscale RGB from intensity. |

## RGB snapshots

| Front | Side |
|---|---|
| ![Front](sculpture-front.png) | ![Side](sculpture-side.png) |

[기둥과 받침대 확대 / Base detail](sculpture-base.png)

RGB from the released OPT file, nearest point per pixel. The views use a 3.6 m horizontal radius around the sculpture. The blue-grey background marks empty pixels. No colour correction, interpolation or denoising was applied.


For the campus view download **RTC360-campus-surface.opt**. The display condition is the survey's surface flag (mask 4). Every retained row is at full precision. RGB, intensity, flags, original scan grid addresses, valid ordinals, sweep and measured range are preserved. The coordinate system is local. Station number and return addresses follow acquisition order. Source aliases and keys identify the public edition. File paths and recording UIDs are excluded from the release. The scanner grid dimensions describe the source sensor, including addresses outside the selected points.

**국립목포해양대 캠퍼스 조형물**은 대한민국 국립목포해양대학교에서 계측한 RTC360 여섯 측점의 정합 결과입니다. 표면 보존 플래그를 적용했고 선택된 영역의 모든 표면점을 원본 해상도로 담았습니다. 높이·바닥·천장 자르기와 RGB 밝기 임계값을 적용하지 않았습니다. 실측점 번호와 유효점 순번은 필터 전 기준입니다. 소형 예제는 주소 조회와 형식 구현 검사용입니다.

## Registration checks

We used all six stations in one network, the standard distance-consistency registration population and all 15 station links. The accepted station matrices and angular corrections were compared with the registered reference. The public edition has the same compressed point payload as its reference. The job name, station aliases, source keys, coordinate unit comment and index digests carry public provenance. An independent full return walk checked the retained XYZ, source address, return order, range bits, RGBI and classification. See [checks](../benchmarks/alignment.json), [the station counts and SHA-256](campus-surface.json) and [the small profile vector](rtc360-campus.json).

## Check both samples

```sh
opt verify RTC360-campus-surface.opt
python3 tools/check_sample.py RTC360-campus-surface.opt samples/campus-surface.json
python3 tools/check_sample.py samples/rtc360-campus.opt samples/rtc360-campus.json
```

The footer check and whole-file digest can be reproduced with Python’s standard library. The Rust CLI also reconstructs and verifies all logical rows. The small vector uses the retained first pose. Local scanner XYZ and registered XYZ are distinct. The round-trip example checks the complete registered stream and measurement words, including original source addresses.

## Use and attribution

For format evaluation, education, research and interoperability tests, credit **OPTLab, Mokpo National Maritime University, Republic of Korea**. Cite the campus, instrument and versioned URL. Preserve this notice in copies. Ask the data owner before republishing measurements under another license or distributing a new dataset. These terms apply to the two scan samples. The code license is in [LICENSE](../LICENSE).
