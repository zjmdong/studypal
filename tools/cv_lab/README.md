# StudyPal 桌面视觉实验台

在仓库根目录运行 `.\setup.ps1` 后双击本目录的 `start.cmd`，或从根目录运行 `.\start.cmd --cv-lab`。实验台与正式应用共用 Rust 的摄像头、纸面跟踪、手部推理和透视映射代码。

从右上角选择摄像头。左侧一直显示原始画面、纸张轮廓和手部标记。切换上方五个页签，可分别查看拉平文档与边缘、手部与指尖、独立方形 ROI、整页准星和 ROI 边框、两秒自动抓拍。转动纸面后坐标也随之转动。

抓拍仅在「自动抓拍」页启用。一次停留只拍一组，移开后可再次触发。「打开抓拍目录」可查看每组的 `document.png`、`roi.png` 和 `coordinates.json`。Debug 构建保存到项目的 `local-data/captures`，Windows 安装版保存到当前用户的 `%LOCALAPPDATA%\com.studypal.tutor\captures`。
