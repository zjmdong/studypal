# StudyPal 语音服务与模型选型

## 配置语音服务

在「设置 → API 配置」分别选择「语音识别」和「语音合成」。选好提供商、填入该服务的密钥后，可用「测试连接」验证当前草稿，再保存设置。识别测试上传一段内置的合成语音“小派”，合成测试使用“你好”。「语音和音色」的试听使用当前选中的合成服务。密钥按服务和地址保存在 Windows 凭据管理器中。

| 提供商 | 默认识别模型或资源 | 默认合成模型 / 音色 | 开通与文档 |
| --- | --- | --- | --- |
| DeepSeek | 内置 ASR | 内置 TTS / stella | 使用 DeepSeek API Key。[识别](https://api-docs.deepseek.com/guides/asr/) · [合成](https://api-docs.deepseek.com/guides/tts/) |
| 智谱 | glm-asr-2512 | glm-tts / tongtong | 使用智谱开放平台 API Key。[识别](https://docs.bigmodel.cn/cn/guide/models/sound-and-video/glm-asr-2512) · [合成](https://docs.bigmodel.cn/api-reference/模型-api/文本转语音) |
| 硅基流动 | FunAudioLLM/SenseVoiceSmall | FunAudioLLM/CosyVoice2-0.5B / alex | 使用硅基流动中国站 Key。自定义系统音色时需填写完整的“模型名:音色名”。[识别](https://docs.siliconflow.cn/docs/api/audio-transcriptions-post) · [合成](https://docs.siliconflow.cn/docs/api/audio-speech-post) |
| 阿里云百炼 | qwen3-asr-flash | qwen3-tts-flash / Cherry | 默认北京地域。识别使用兼容模式的多模态输入，合成使用 DashScope 原生流式接口。工作空间专属地址可手动填写。[识别](https://help.aliyun.com/zh/model-studio/qwen-asr-api-reference) · [合成](https://help.aliyun.com/zh/model-studio/qwen-tts-api) |
| 火山引擎 / 豆包 | volc.bigasr.auc_turbo | doubao-seed-tts-3.0 / 团子 | 使用豆包**语音**控制台的新版 API Key，开通录音文件极速识别和所选 3.0 音色权限。识别项填写资源 ID。[识别](https://docs.volcengine.com/docs/doubao-voice/large-model-recording-file-lite-recognition-api?lang=zh) · [合成](https://docs.volcengine.com/docs/doubao-voice/seed-tts-3-0-http-streaming?lang=zh) |

自定义服务可填本机地址，例如 `http://127.0.0.1:8000/v1`，并填入服务接受的模型 ID。识别须接收 `POST /audio/transcriptions` 的 multipart WAV 并返回带有 `text` 的 JSON。合成须接收 `POST /audio/speech` 的 `input/model/voice/response_format`，返回 24 kHz、单声道、16 位小端裸 PCM。服务可在输出端重采样。首段音频到达后即可播放。

## 下一轮看题模型评估

2026-12-04 核对的人民币公开单价。表中按每百万 token 计，取常规在线、短上下文、输入缓存未命中档位。视觉 token 数和推理输出会影响每道题的实际费用。

| 视觉语言模型 | 输入 / 输出（元） | 在 StudyPal 中适合验证什么 |
| --- | --- | --- |
| DeepSeek Flash，现有基线 | 空闲 1 / 4，高峰 2 / 8 | 保留同题辅导结果和起声时间作为基准。[官方定价](https://api-docs.deepseek.com/zh-cn/quick_start/pricing/) |
| 阿里 Qwen3.8-Flash | 北京 0.8 / 2.7 | 首选对照。支持同时输入题图与文字，可测多轮追问、首句和公式推理。[能力](https://help.aliyun.com/zh/model-studio/text-generation-model) · [价格](https://help.aliyun.com/zh/model-studio/model-pricing) |
| 豆包 Seed 2.1 Lite | 非音频输入 0.8 / 输出 2.7 | 比较整页和指尖局部同时输入后的定位、中文讲解及首句等待。[方舟定价](https://docs.volcengine.com/docs/82379/1544106?lang=zh) |
| 智谱 GLM-4.6V-Flash | 免费 | 适合作为低成本的看题基线，实测高峰可用性、手写符号辨识和数学正确率。[模型说明](https://docs.bigmodel.cn/cn/guide/models/vlm/glm-4.6v) |
| 阿里 Qwen3-VL-Flash | 北京 ≤32K 为 0.15 / 1.5 | 比较使用视觉专用轻量模型时，复杂题的准确率与单轮成本。[模型定价](https://help.aliyun.com/zh/model-studio/qwen3-vl-flash) |

这些候选的教学表现还需同题评测。应使用同一组整页图、指尖 ROI 和学生问题，分别记录指对行、读对公式、讲对下一步、提前给出整题答案的比例，并计时从学生说完到第一句有意义的语音。协议上还需验证多图、流式输出和要求的 JSON 结构能同时工作。

## 本地语音验证

测试机为 Windows、Ryzen 9 7940HS、RTX 4060 Laptop 8 GB。以下两项实测均只用 4 个 CPU 线程，每条录音或短句先运行一次，再取后续 5 次的中位数。

| 模型 | 初次加载 | 已加载后的模型耗时 |
| --- | --- | --- |
| SenseVoice int8 / sherpa-onnx | 2.10 秒 | 4.89 秒中文数学提问识别耗时 130 ms，4.84 秒中文追问耗时 156 ms，两句转写语义正确。3.93 秒英文提问耗时 131 ms，将 “Hey Pal” 写成了 “Hey palal”。使用 Windows 合成语音。 [模型](https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17) |
| VITS / AISHELL-3 | 3.90 秒 | “先看等号的左边”整句合成耗时 74 ms，生成 2.09 秒音频。此模型原始输出只有 8 kHz，适合验证时延。[模型说明](https://k2-fsa.github.io/sherpa/onnx/tts/pretrained_models/vits.html) |

学生端可以继续使用同一个麦克风、设置页、消息和播放器。模型提前加载，ASR 在句末拿到整段音频后转写，TTS 收到第一句解释后开始合成。做成本地可选服务时可按需下载权重，保持主安装包轻量。上表的耗时只覆盖模型计算；真实起声还包含句尾判定、看题模型、重采样和播放缓冲。

0.1.10 安装包中的桌面程序通过自定义兼容接口调用了这两个本地模型。内置测试录音被转写为“小派。”，试听请求收到 108186 个 24 kHz 采样点。测试使用单独启动的本机服务，模型权重保存在开发缓存中。

| 下一轮本地候选 | 适用场景 |
| --- | --- |
| Qwen3-ASR-0.6B | 中英混说、数学术语和口音。与 SenseVoice 对照准确率和处理时间。[项目](https://github.com/QwenLM/Qwen3-ASR) |
| Qwen3-TTS-12Hz-0.6B-CustomVoice | 优先试听的老师音色。含中英文预设音色，模型支持流式合成；需要选择能实际流式输出的推理后端。[项目](https://github.com/QwenLM/Qwen3-TTS) |
| GPT-SoVITS | 适合复现固定老师的声音。官方提供 Windows 整合环境和流式 HTTP 服务，需对接参考音频参数并转换 API 和输出格式。[项目](https://github.com/RVC-Boss/GPT-SoVITS) · [HTTP 接口](https://github.com/RVC-Boss/GPT-SoVITS/blob/main/api_v2.py) |
| IndexTTS | 适合考察语气和情绪可控的讲解。优先测试短句首包时间、连续追问和中途打断。[项目](https://github.com/index-tts/index-tts) |

这四个候选本次做了文档评估。8 GB 显存机器的实际速度、音质和摄像头同时工作时的资源占用，需按所选模型及推理后端单独测量。
