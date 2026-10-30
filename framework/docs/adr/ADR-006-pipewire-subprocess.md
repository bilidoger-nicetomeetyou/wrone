# ADR-006：音频采集与播放使用 PipeWire 子进程

- 状态：Accepted
- 日期：2026-10-30
- 决策者：ARCH、VOICE
- 关联冻结面：F-04、F-07

## 背景

本机没有 ALSA/PipeWire 开发头文件与 `pkg-config`，也没有 sudo。直接链接 `libpipewire` 或 `libasound` 不可行。

## 决策

- 采集：`pw-record --rate 16000 --channels 1 --format s16 -`，stdout 按 20ms 块读取，转换为 f32。
- 播放：将合成音频写临时 WAV，调用 `pw-play <file>`；停止时终止子进程。
- 所有参数通过 `Command` 数组传递，不经 shell。
- 采集/播放均在独立线程，主线程只接收事件（F-04）。
- 设备选择通过 `--target` 传入，设备名来自配置或枚举结果。

## 后果

- 依赖 `pw-record`/`pw-play` 存在；`doctor` 必须检查并在缺失时给出安装提示。
- 子进程生命周期必须与 daemon 绑定，退出时回收，避免孤儿进程占用麦克风。
- 后续若具备开发头文件，可在 `audio` 内替换为原生后端，契约不变。
