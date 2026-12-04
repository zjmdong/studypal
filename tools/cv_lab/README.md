# 桌面视觉实验台

将试卷平放在 C920 下方，保留四周边界。伸出食指，其他手指自然收拢，指住一处约两秒。左侧显示实时摄像头、文档候选框、四角与手部骨架，右侧可切换五项实验。关掉窗口会释放摄像头。推理和抓拍均在本机运行。

## Windows 启动

以下命令从仓库根目录执行，使用 64 位 Python 3.11（带 Tk）。首次安装依赖和准备 YOLO 权重需要联网。

```powershell
python -m venv .venv
.\.venv\Scripts\python -m pip install -r tools\cv_lab\requirements.txt
.\.venv\Scripts\python tools\cv_lab\models.py
.\tools\cv_lab\start.cmd
```

环境准备好后，可直接双击 `tools\cv_lab\start.cmd`。程序按设备名选择 C920，并请求 1920 × 1080。左下角显示实际分辨率和处理帧率。纸面默认顺时针旋转 90°，适配当前横装测试台，可在窗口内调整。

| 板块 | 可观察的结果 |
| --- | --- |
| 文档与透视 | 蓝色候选框来自 YOLO11。绿色四边与四个角来自 OpenCV，右侧显示透视矫正结果。勾选“查看纸张边缘图”可查看 Canny 中间结果。 |
| 手部与指尖 | MediaPipe 跟踪每只手的 21 个关键点，局部放大骨架，红圈标出食指尖。下方显示原始帧像素坐标。用手指关节伸直程度区分指向与摊掌。 |
| 坐标与 ROI | 同一张单应矩阵用于拉平纸面和变换指尖坐标。右侧显示以指尖为中心的原始局部像素，默认 320 × 192。靠近纸边时用白色补齐，保持尺寸与中心位置。 |
| ROI 标注 | 拉平后的整页叠加红色十字和红色 ROI 边框。框在纸边裁切，十字仍落在映射得到的真实位置。 |
| 自动抓拍 | 同一次有效指向在拉平纸面的 12 像素半径内连续停留 2 秒后保存一组。进度条显示计时，右侧保留最近一次抓拍。所有板块共用抓拍逻辑。 |

离开纸面、收手、两个指向并存、页面明显移动或观测间隔超过 0.5 秒会重置计时。指尖移出停留半径后从新位置重新计时。持续指住同一处只保存一次。

## 输出

每次成功抓拍在 `local-data/captures/` 下创建一个独立目录。通过窗口的“打开抓拍目录”按钮可查看最近一组。

- `document.png` 是带十字和红框的完整矫正图。
- `roi.png` 是同一帧的独立局部原图，保留文字与指尖像素。
- `coordinates.json` 记录相机与纸面指尖坐标、选取的四角、3 × 3 单应矩阵、ROI 起点与尺寸。坐标以各图左上角为原点，向右、向下为正。补白时 ROI 起点可以为负。

## 回放与验证

```powershell
.\.venv\Scripts\python -m unittest discover -s tools/cv_lab -v
.\.venv\Scripts\python tools/cv_lab/lab.py --headless --camera C920 --frames 80
.\.venv\Scripts\python tools/cv_lab/lab.py --video local-data/example.mp4 --roi 384 224 --rotate 0
```

把示例视频路径换成本地录像。回放按视频时间戳判断两秒停留，可用 `--headless` 无窗口运行。结束时输出总帧数、识别出文档的帧数、手部与有效指向帧数、抓拍数和处理速度。使用 `--radius` 调整容差，`--output` 设置保存目录，`--opencv-only` 可关闭 YOLO 并单测轮廓算法。

## 检测方法和适用范围

YOLO11 定期提供文档候选范围。OpenCV 每帧对亮度分割和边缘轮廓拟合凸四边形，结合边缘支持、面积、文档候选框和指向位置选择纸面。边缘持续可见时复用它来稳定被手部分遮挡的纸角。多页重叠、边界超出画面、白纸与桌面颜色接近时可能选错。当前单应变换适用于近似平面的纸张，打开的书沿书脊明显弯曲时会保留局部变形。[文档检测权重与模型卡](https://huggingface.co/7rplus/pagescan-weights/tree/045db66468235bebc541a2ba3b78d201e3ec6252) · [OpenCV 几何变换](https://docs.opencv.org/4.x/da/d54/group__imgproc__transform.html)

MediaPipe 给出的是摄像头看到的食指指尖。手指悬在纸面上方时，单摄像头会产生视差。它适合验证“指到哪里”，尚需用更多真人姿势量化定位误差。YOLO 权重按固定版本与 SHA-256 校验，保存在被 Git 忽略的 `local-data/models/`。手部模型随固定版本的 MediaPipe 安装。[MediaPipe Hands](https://chuoling.github.io/mediapipe/solutions/hands.html)
