"""Local five-stage viewer. The live camera stays visible while inspecting any stage."""
import os
import tkinter as tk
from tkinter import messagebox, ttk

import cv2
import numpy as np
from PIL import Image, ImageTk


class Preview(tk.Canvas):
    def __init__(self, parent):
        super().__init__(parent, bg="#111820", highlightthickness=0, width=100, height=100)

    def show(self, frame=None, message=""):
        self.delete("all")
        w, h = self.winfo_width(), self.winfo_height()
        if frame is None or min(w, h) < 8:
            self.create_text(w/2, h/2, text=message, fill="#c6d2d6", font=("Microsoft YaHei UI", 11))
            return
        ih, iw = frame.shape[:2]
        scale = min(w/iw, h/ih)
        small = cv2.resize(frame, (max(1, round(iw*scale)), max(1, round(ih*scale))),
                           interpolation=cv2.INTER_AREA if scale < 1 else cv2.INTER_LINEAR)
        if small.ndim == 3:
            small = cv2.cvtColor(small, cv2.COLOR_BGR2RGB)
        self.photo = ImageTk.PhotoImage(Image.fromarray(small))
        self.create_image(w/2, h/2, image=self.photo)


STAGES = ("文档与透视", "手部与指尖", "坐标与 ROI", "ROI 标注", "自动抓拍")


class LabWindow:
    def __init__(self, root, source, workflow, output, cameras, switch_camera):
        self.root, self.workflow, self.output = root, workflow, output
        self.last_image = self.last_folder = None
        self.last_obs = None
        root.title("StudyPal · 桌面视觉实验台")
        root.geometry("1200x780")
        root.minsize(820, 540)
        self.bg, self.ink = "#edf2f1", "#173033"
        root.configure(bg=self.bg)
        banner = tk.Frame(root, bg="#173033", padx=18, pady=9)
        banner.pack(fill="x")
        tk.Label(banner, text="StudyPal   /   桌面视觉实验台", bg="#173033", fg="white",
                 font=("Microsoft YaHei UI", 15, "bold")).pack(side="left")
        self.source = source
        self.switch_camera = switch_camera
        self.camera = ttk.Combobox(banner, values=cameras or [source], width=30,
                                   state="readonly" if cameras else "disabled")
        self.camera.set(source)
        self.camera.pack(side="right")
        self.camera.bind("<<ComboboxSelected>>", self.change_camera)
        self.stage = tk.IntVar(value=0)
        nav = tk.Frame(root, bg=self.bg, padx=12, pady=8)
        nav.pack(fill="x")
        for index, name in enumerate(STAGES):
            tk.Radiobutton(nav, text=name, variable=self.stage, value=index, indicatoron=False,
                           padx=12, pady=5, bg="white", fg=self.ink, selectcolor="#b2e7d4",
                           relief="flat", font=("Microsoft YaHei UI", 10)).pack(side="left", padx=3)
        body = tk.Frame(root, bg=self.bg, padx=15)
        body.pack(fill="both", expand=True)
        body.rowconfigure(1, weight=1)
        body.columnconfigure(0, weight=3, uniform="view")
        body.columnconfigure(1, weight=2, uniform="view")
        tk.Label(body, text="摄像头与检测叠层", bg=self.bg, fg=self.ink,
                 font=("Microsoft YaHei UI", 11, "bold")).grid(row=0, column=0, sticky="w", pady=5)
        self.heading = tk.Label(body, bg=self.bg, fg=self.ink, font=("Microsoft YaHei UI", 11, "bold"))
        self.heading.grid(row=0, column=1, sticky="w", padx=(10, 0))
        self.live, self.detail = Preview(body), Preview(body)
        self.live.grid(row=1, column=0, sticky="nsew")
        self.detail.grid(row=1, column=1, sticky="nsew", padx=(10, 0))
        controls = tk.Frame(root, bg=self.bg, padx=15, pady=5)
        controls.pack(fill="x")
        self.metrics = tk.StringVar(value="正在读取画面…")
        tk.Label(controls, textvariable=self.metrics, bg=self.bg, fg=self.ink,
                 font=("Microsoft YaHei UI", 10)).pack(anchor="w")
        actions = tk.Frame(controls, bg=self.bg)
        actions.pack(fill="x", pady=(3, 0))
        self.edge = tk.BooleanVar(value=False)
        ttk.Checkbutton(actions, text="查看纸张边缘图", variable=self.edge,
                        command=self.redraw).pack(side="left")
        ttk.Button(actions, text="纸面旋转 90°", command=self.rotate).pack(side="left", padx=8)
        if os.name == "nt":
            ttk.Button(actions, text="打开抓拍目录", command=self.open_folder).pack(side="right")
        self.progress = ttk.Progressbar(actions, maximum=2, length=110)
        self.status = tk.StringVar(value="")
        self.status_label = tk.Label(actions, textvariable=self.status, bg=self.bg, fg=self.ink)
        self.status_label.pack(side="left")
        self.stage.trace_add("write", self.change_stage)

    @property
    def automatic(self):
        return self.stage.get() == 4

    def change_stage(self, *_):
        self.workflow.dwell.reset()
        self.progress["value"] = 0
        self.status.set("")
        if self.automatic:
            self.progress.pack(side="left", padx=(10, 4), before=self.status_label)
        else:
            self.progress.pack_forget()
        self.redraw()

    def change_camera(self, _event=None):
        requested = self.camera.get()
        if requested == self.source:
            return
        self.workflow.dwell.reset()
        try:
            self.workflow = self.switch_camera(requested)
        except (OSError, RuntimeError, cv2.error) as error:
            self.camera.set(self.source)
            messagebox.showerror("相机切换失败", str(error), parent=self.root)
            return
        self.source = requested
        self.last_obs = self.last_folder = self.last_image = None
        self.progress["value"] = 0
        self.live.show(message="正在读取新相机…")
        self.detail.show()

    def rotate(self):
        self.workflow.rotation = (self.workflow.rotation + 90) % 360
        self.workflow.dwell.reset()

    def open_folder(self):
        self.output.mkdir(parents=True, exist_ok=True)
        os.startfile(self.last_folder or self.output)

    def update(self, obs, rate, saved=None):
        self.last_obs = obs
        if saved:
            self.last_folder, self.last_image = saved, obs.target.marked
        self.live.show(obs.live)
        h, w = obs.live.shape[:2]
        coords = lambda p: "—" if p is None else f"({p[0]}, {p[1]})"
        tips = " / ".join(coords(hand.tip) for hand in obs.hands) or "—"
        self.metrics.set(f"{w} × {h}   ·   {rate:.1f} FPS     |     "
                         f"手部 {len(obs.hands)}     指尖 {tips}     纸面 {coords(obs.point)}")
        self.progress["value"] = obs.elapsed
        if not self.automatic:
            message = ""
        elif obs.fired:
            message = "已抓拍，移动指尖或收手后可再次触发"
        elif obs.point is not None:
            message = f"指向停留   {obs.elapsed:.1f} / 2.0 秒"
        elif obs.page is None:
            message = "等待可辨认四边的纸面"
        elif sum(hand.pointing for hand in obs.hands) > 1:
            message = "检测到两个指向，请保留一个指向"
        else:
            message = "等待食指指向纸面"
        self.status.set(message)
        self.redraw()

    def redraw(self):
        obs = self.last_obs
        if obs is None:
            return
        index = self.stage.get()
        frame, missing = None, "等待纸面上的有效指向"
        if index == 0:
            title = "边缘检测" if self.edge.get() else "透视矫正"
            frame = obs.edges if self.edge.get() else (obs.page.image if obs.page else None)
            missing = "等待完整的纸面边界"
        elif index == 1:
            title, missing = "手部关键点与食指指尖", "等待手进入画面"
            if obs.hands:
                if any(hand.partial for hand in obs.hands):
                    title = "局部指尖与可见指段"
                points = [p for hand in obs.hands for p in hand.pixels]
                x, y, w, h = cv2.boundingRect(np.asarray(points))
                ih, iw = obs.live.shape[:2]
                frame = obs.live[max(0, y-24):min(ih, y+h+24), max(0, x-24):min(iw, x+w+24)]
        elif index == 2:
            title = "独立 ROI"
            frame = obs.target.crop if obs.target else None
            if frame is not None:
                title += f"   ·   {frame.shape[1]} × {frame.shape[0]}"
        elif index == 3:
            title = "纸面上的十字与 ROI 边界"
            frame = obs.target.marked if obs.target else None
        else:
            title, missing = "最近一次自动抓拍", "完成 2 秒停留后，这里会保留抓拍结果"
            frame = self.last_image
        self.heading.configure(text=title)
        self.detail.show(frame, missing)
