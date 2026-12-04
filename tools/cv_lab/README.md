# 桌面视觉实验台

将试卷平放在摄像头下方，保留四周边界。在“自动抓拍”页伸出食指，指住一处两秒即可保存。其余四页可以持续观察和调整。左侧显示实时摄像头与检测叠层，右侧显示当前实验结果。关掉窗口会释放摄像头。推理和抓拍均在本机运行。

## Windows 启动

以下命令从仓库根目录执行，使用 64 位 Python 3.11（带 Tk）。首次安装依赖和准备 YOLO 权重需要联网。

```powershell
python -m venv .venv
.\.venv\Scripts\python -m pip install -r tools\cv_lab\requirements.txt
.\.venv\Scripts\python tools\cv_lab\models.py
.\tools\cv_lab\start.cmd
```

环境准备好后，可直接双击 `tools\cv_lab\start.cmd`。默认优先选择 C920，并请求 1920 × 1080。右上角的下拉框可切换已连接的摄像头。切换后会清空上一台设备的跟踪和停留记录。左下角显示实际分辨率和处理帧率。纸面默认顺时针旋转 90°，适配当前横装测试台，可在窗口内调整。

| 板块 | 可观察的结果 |
| --- | --- |
| 文档与透视 | 蓝色候选框来自 YOLO11。绿色四边与四个角来自 OpenCV，右侧显示透视矫正结果。勾选“查看纸张边缘图”可查看 Canny 中间结果。 |
| 手部与指尖 | MediaPipe 跟踪完整手的 21 个关键点。灰色表示检测到手，当前姿势未判为指向。黄色表示已判为指向。从画面边缘伸入纸面的单指也可以通过轮廓定位，右侧放大可见指段并标出指尖。下方给出滤波后的相机坐标。 |
| 坐标与 ROI | 同一张单应矩阵用于拉平纸面和变换指尖坐标。以指尖为中心截取正方形，默认边长为矫正图短边的 44%。靠近纸边时用白色补齐，保持尺寸与中心位置。 |
| ROI 标注 | 拉平后的整页叠加红色十字和红色 ROI 边框。边框宽 1.5 像素，十字宽 0.9375 像素，采用像素覆盖率混色。 |
| 自动抓拍 | 同一次有效指向在拉平纸面的 12 像素半径内停留 2 秒后保存一组。进度条显示计时，右侧保留最近一次抓拍。切出本页立即清零，重新进入后从头计时。 |

关键点经过三帧中值与自适应低通滤波，移动时提高跟随速度，静止时压低抖动。最多 0.14 秒的短暂漏检可暂停计时，缺失时间不计入两秒。离开纸面、较长漏检、两个指向并存或明显移位会重置计时。持续指住同一处只保存一次。

## 输出

每次成功抓拍在 `local-data/captures/` 下创建一个独立目录。通过窗口的“打开抓拍目录”按钮可查看最近一组。

- `document.png` 是带十字和红框的完整矫正图。
- `roi.png` 是同一帧的独立局部原图，保留文字与指尖像素。
- `coordinates.json` 记录相机与纸面指尖坐标、选取的四角、3 × 3 单应矩阵、ROI 起点与尺寸。坐标以各图左上角为原点，向右、向下为正。补白时 ROI 起点可以为负。

## 回放与验证

```powershell
.\.venv\Scripts\python -m unittest discover -s tools/cv_lab -v
.\.venv\Scripts\python tools/cv_lab/lab.py --headless --camera C920 --frames 80
.\.venv\Scripts\python tools/cv_lab/lab.py --headless --auto-capture --video local-data/example.mp4
.\.venv\Scripts\python tools/cv_lab/lab.py --video local-data/example.mp4 --roi 384 224 --rotate 0
```

把示例视频路径换成本地录像。回放使用视频时间戳。无窗口模式默认只观察，显式传入 `--auto-capture` 才会保存。结束时输出总帧数、识别出文档的帧数、手部与有效指向帧数、抓拍数和处理速度。使用 `--radius` 调整容差，`--output` 设置保存目录，`--opencv-only` 可关闭 YOLO 并单测 OpenCV 算法。

## 检测方法和适用范围

首次定位和丢失时使用 YOLO11 文档候选与 OpenCV 轮廓。锁定后，从参考帧双向跟踪纸角和纸面特征，以跨越纸面的内点估计短时仿射运动，并校验当前至少三条边的证据。静止时保持角点，小幅移动时据此预测遮住的角。证据不足时重新定位。多页重叠或纸面显著弯曲时仍可能选错边界或保留局部变形。[文档检测权重与模型卡](https://huggingface.co/7rplus/pagescan-weights/tree/045db66468235bebc541a2ba3b78d201e3ec6252) · [OpenCV 几何变换](https://docs.opencv.org/4.x/da/d54/group__imgproc__transform.html)

局部指尖检测依赖纸面边界、肤色与可见指段的形状。它估计最明确的指尖位置。只露出指段时无法判断具体是哪根手指。手套、彩色灯光或多指轮廓相近时可能无法定位。

MediaPipe 给出的是摄像头看到的食指指尖。手指悬在纸面上方时，单摄像头会产生视差。它适合验证“指到哪里”，尚需用更多真人姿势量化定位误差。YOLO 权重按固定版本与 SHA-256 校验，保存在被 Git 忽略的 `local-data/models/`。手部模型随固定版本的 MediaPipe 安装。[MediaPipe Hands](https://chuoling.github.io/mediapipe/solutions/hands.html)
