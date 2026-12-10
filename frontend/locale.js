"use strict";

const english = {
  开发者面板: "Developer panel", 运行演示回合: "Run demo turn", 回合记录: "Turn history",
  导出本轮: "Export turn", "已导出到 {path}": "Exported to {path}", 暂无回合记录: "No turns recorded yet",
  无记录: "No entries", 首字: "First token", 总耗时: "Total time", "输入 / 缓存 / 输出": "Input / cached / output",
  上下文账本: "Context ledger", 上下文块: "Context block", 条目: "Entries", 稳定前缀: "Stable prefix",
  项目与档案: "Project and profile", 召回: "Recall", 检查点: "Checkpoint", 最近回合: "Recent turns", 场景: "Scene",
  本轮输入: "Current input", 已发送的消息: "Messages sent", 工具调用和结果: "Tool calls and results",
  压缩记录: "Compactions", 进行中: "In progress", 已完成: "Completed", 已取消: "Canceled", 失败: "Failed", 错误: "Errors",
  找不到该回合: "Turn unavailable", 导出失败: "Export failed", 找不到下载目录: "Downloads folder unavailable",
  开发者模式已关闭: "Developer mode is off", 演示回合失败: "Demo turn failed",
  "无法打开对话数据库，本次对话仍可查看。": "Couldn’t open the conversation database. You can still view this session.",
  "对话存储失败，请重试。": "Couldn’t access the conversation store. Try again.",
  "对话历史导入失败，下次打开时将重试。": "Couldn’t import chat history. StudyPal will retry at the next launch.",
  软件更新: "Software updates",
  当前版本: "Current version",
  自动检查更新: "Automatically check for updates",
  更新源: "Update source",
  自动选择: "Automatic",
  检查更新: "Check for updates",
  正在检查更新: "Checking for updates…",
  已是最新版本: "You’re up to date.",
  "发现新版本 {version}": "StudyPal {version} is available",
  "更新失败 · {detail}": "Update failed · {detail}",
  "正在从 {source} 下载 · {size} MB": "Downloading from {source} · {size} MB",
  "安装包已验证。Windows 将请求管理员权限，安装后会重新打开 StudyPal。": "The installer has been verified. Windows will ask for administrator permission and reopen StudyPal after installation.",
  下载进度: "Download progress",
  取消下载: "Cancel download",
  已取消下载: "Download canceled",
  安装并重启: "Install and restart",
  立即更新: "Update now",
  稍后: "Later",
  跳过此版本: "Skip this version",
  已跳过此版本: "This version is skipped.",
  更新任务进行中: "An update operation is already running.",
  更新信息已过期: "Check for updates again.",
  安装包签名或签名版本无效: "Invalid installer signature or signed version.",
  连接更新源超时: "The update source timed out.",
  无法连接更新源: "Could not connect to the update source.",
  更新清单不可用: "The update manifest is unavailable.",
  没有适用的安装包: "No installer is available for this platform.",
  安装包地址与更新源不符: "The installer URL does not match this source.",
  未知更新源: "Unknown update source.",
  该源缺少此版本: "This version is missing from the mirror.",
  请先结束实时学习: "Finish the live session first.",
  打开侧边栏: "Open sidebar",
  对话记录: "Chat history",
  侧边栏: "Sidebar",
  对话: "Chat",
  收起侧边栏: "Close sidebar",
  新对话: "New chat",
  历史对话: "Previous chats",
  用户设置: "User settings",
  设置: "Settings",
  我: "Me",
  本地用户: "Local user",
  实时画面: "Live camera",
  纸面画面: "Desk view",
  实时纸面和指尖定位: "Live page and fingertip tracking",
  数学练习: "Math practice",
  代数: "Algebra",
  解方程: "Solve the equation",
  示例题面: "Sample worksheet",
  等待摄像头: "Waiting for camera",
  查看示例题面: "Show sample worksheet",
  麦克风未开启: "Microphone off",
  麦克风输入电平: "Microphone level",
  开启摄像头: "Turn camera on",
  开启麦克风: "Turn mic on",
  结束学习: "End session",
  与小派对话: "Chat with Pal",
  学习对话: "Study chat",
  "今天想一起弄懂什么？": "What shall we work through?",
  "我是小派。直接问我，或打开摄像头，一起看纸上的题。":
    "Ask me a question, or turn on your camera and we’ll look at your work together.",
  对话消息: "Chat messages",
  给小派发消息: "Message Pal",
  "把你卡住的那一步告诉我…": "Which step are you stuck on?",
  图片: "Images",
  文件: "Files",
  添加图片或文件: "Add images or files",
  "添加图片、PDF 或文本文件": "Attach images, PDFs, or text files",
  开始学习: "Start session",
  直接提问: "Ask aloud",
  朗读回复: "Read replies aloud",
  指尖停留唤醒: "Wake by pointing",
  关闭指尖停留唤醒: "Turn off wake by pointing",
  "开启指尖停留唤醒（1.5 秒）": "Turn on wake by pointing for 1.5 seconds",
  关闭回复朗读: "Turn off spoken replies",
  开启回复朗读: "Turn on spoken replies",
  发送消息: "Send message",
  松开以添加附件: "Drop to attach",
  "示例题图未能打开，请再试一次。": "Couldn’t open the example worksheet. Please try again.",
  看一道例题: "Try an example",
  理清解题思路: "Find a starting point",
  换一道练习: "Practice another",
  关闭设置: "Close settings",
  设置板块: "Settings sections",
  通用: "General",
  语音和音色: "Voice & audio",
  "API 配置": "API services",
  关于: "About",
  "选择学习时使用的设备和界面外观。":
    "Choose your language, devices, and appearance.",
  界面语言: "Language",
  默认摄像头: "Default camera",
  系统默认摄像头: "System default camera",
  分辨率: "Resolution",
  画面范围: "Camera view",
  自动识别纸张: "Detect the page",
  整个画面: "Whole picture",
  画面旋转: "Rotate picture",
  图像处理: "Page image",
  原图: "Original",
  增强: "Enhanced",
  黑白: "Black and white",
  自动曝光: "Adjust exposure",
  不旋转: "No rotation",
  "顺时针 90°": "90° clockwise",
  "逆时针 90°": "90° counterclockwise",
  "（默认）": " (default)",
  默认麦克风: "Default microphone",
  系统默认麦克风: "System default microphone",
  "未能更新设备列表，重新打开设置可重试。": "Couldn’t update devices. Reopen settings to try again.",
  外观: "Appearance",
  跟随系统: "Use system setting",
  浅色: "Light",
  深色: "Dark",
  动态效果: "Motion",
  跟随系统偏好: "Use system preference",
  减少动效: "Reduce motion",
  本地昵称: "Nickname",
  我的学习偏好: "My learning preferences",
  "例如：先举例，再给公式。所有配置共用。":
    "For example, show an example before the formula. Applies to all profiles.",
  辅导配置: "Tutor profile",
  新增配置: "Add profile",
  删除配置: "Delete profile",
  "删除「{name}」？": "Delete “{name}”?",
  "删除后无法恢复。保存设置后生效。": "This can't be undone. It takes effect when you save settings.",
  删除: "Delete",
  系统提示词: "System prompt",
  查看发送给模型的完整提示词: "View the full prompt sent to the model",
  完整提示词: "Full system prompt",
  "选择小派的声音，试听当前的语速和音量。":
    "Choose a voice and listen at your preferred speed and volume.",
  中文唤醒词: "Chinese wake word",
  英文唤醒词: "English wake word",
  "自定义唤醒词": "Custom wake word",
  "可选，中文或英文": "Optional · Chinese or English",
  "训练唤醒词": "Train a wake word",
  "开始训练": "Start training",
  "要训练的唤醒词": "Wake word to train",
  "录入唤醒词": "Record your wake word",
  "返回语音设置": "Back to voice settings",
  "停止回答": "Stop answering",
  "已停止回答": "Stopped",
  "已停止回答，可以继续提问": "Stopped. Ask another question when you're ready.",
  "重新训练唤醒词": "Retrain wake words",
  "已训练的唤醒词：{phrases}": "Trained wake words: {phrases}",
  "重新训练唤醒词？": "Retrain wake words?",
  "这会清除所有已训练的唤醒词数据，恢复默认状态，然后重新开始训练。":
    "This clears all wake word training, restores the defaults, and starts training again.",
  "重新训练": "Retrain",
  "训练数据已清除，保存设置后生效。": "Training cleared. Save settings to apply.",
  "要训练新的唤醒词吗？": "Train your new wake word?",
  "训练「{phrase}」后，小派能更可靠地听出你的声音。":
    "After training “{phrase}”, StudyPal recognizes your voice more reliably.",
  "去训练": "Train now",
  "导出诊断日志": "Export diagnostic log",
  "只记录各模块的运行情况与 CPU、内存占用，不含对话内容、照片、录音和密钥。":
    "Records only how each part of StudyPal ran and its CPU and memory use. No conversations, photos, recordings or keys.",
  "诊断日志已导出": "Diagnostic log exported",
  "文件已保存到“下载”文件夹并为你选中。遇到问题时，可以把这个 zip 文件发给开发者帮助排查。":
    "The file is saved in your Downloads folder and selected for you. If something goes wrong, send this zip file to the developer to help find the cause.",
  "无法导出诊断日志": "Couldn't export the diagnostic log",
  "知道了": "OK",
  "第 {n} / 5 次": "Sample {n} of 5",
  "请说出这个词": "Say this phrase",
  "低头看着桌面，再说一次": "Look down at your desk and say it again",
  "这次轻声一点": "Say it a little more quietly",
  "说完唤醒词，接着问一个简短的问题": "Say the phrase, then ask a short question",
  "最后一次，像平时一样说": "One last time, in your usual voice",
  "还没听到你，请靠近麦克风说出唤醒词。": "No speech heard yet. Move closer to your microphone and say the phrase.",
  "听到了，正在录入…": "Listening to your phrase…",
  "正在准备麦克风…": "Getting the microphone ready…",
  "正在确认…": "Checking…",
  "录入完成": "Recording complete",
  "停一下，再说一次唤醒词。": "Pause for a moment, then say the phrase again.",
  "周围声音太大，请换个安静的位置再训练。": "Move somewhere quieter, then start training again.",
  "「{phrase}」已训练，保存设置后生效。": "“{phrase}” is trained. Save settings to apply.",
  "录音有削波，请离麦克风稍远一些再试。": "The recording clipped. Move a little further from the microphone and try again.",
  "未能确认唤醒词，请自然地再说一次。": "Wake word not confirmed. Try saying it again naturally.",
  "样本差异过大，请重新开始训练。": "The samples were inconsistent. Start again from the first sample.",
  "麦克风没有返回音频": "No audio received from the microphone.",
  "麦克风正在录入": "Another recording is in progress.",
  "录入已取消": "Recording cancelled.",
  "请选择要训练的唤醒词": "Select a wake word to train.",
  音色: "Voice",
  服务默认: "Service default",
  "Stella · 海星（女声）": "Stella · female",
  "Tide · 暗潮（男声）": "Tide · male",
  "自定义音色…": "Custom voice…",
  "兼容服务音色 ID": "Custom voice ID",
  朗读语调: "Speaking style",
  自然: "Natural",
  轻快: "Bright",
  沉稳: "Calm",
  语速: "Speed",
  音量: "Volume",
  朗读文字聊天回复: "Read text chat replies aloud",
  试听音色: "Preview voice",
  "默认使用 DeepSeek。保存设置后，密钥将按服务保存在 Windows 凭据管理器中。":
    "DeepSeek is the default. Saving settings stores each service’s key in Windows Credential Manager.",
  服务: "Service",
  对话模型: "Chat model",
  语音识别: "Speech recognition",
  语音合成: "Speech synthesis",
  "请求地址（也可填写 Base URL）": "Endpoint or base URL",
  模型名称: "Model name",
  语音服务提供商: "Speech provider",
  智谱: "Zhipu AI",
  硅基流动: "SiliconFlow",
  阿里云百炼: "Alibaba Cloud Model Studio",
  "火山引擎 / 豆包": "Volcengine / Doubao",
  "自定义（OpenAI 兼容）": "Custom (OpenAI-compatible)",
  "资源 ID": "Resource ID",
  服务提供商的模型标识: "Provider model ID",
  "输入 API Key": "Enter API key",
  显示密钥: "Show key",
  测试连接: "Test connection",
  "指着那一步，开口问，就讲这一步。":
    "Point at the step. Ask out loud. Get a hint for that step.",
  "会看纸面的无感多模态 AI 学习伙伴，陪你在纸上做题。":
    "A nonintrusive multi-modal AI tutor that looks at the paper you are working on.",
  版本: "Version",
  "Windows 桌面版": "Windows desktop",
  取消: "Cancel",
  保存设置: "Save settings",
  确定: "Confirm",
  关闭附件: "Close attachment",
  看题答疑: "Tutor service",
  "每条消息最多添加 6 个附件": "Attach up to six files per message.",
  请填写模型名称: "Enter a model name.",
  "请输入 1 至 5000 字的问题": "Enter a question of 1–5,000 characters.",
  看题服务中断了本轮回答: "The tutor service interrupted this reply.",
  "回答连接提前结束，请重试": "The connection ended early. Try again.",
  模型未返回完整的字幕与朗读稿: "The model returned an incomplete reply.",
  模型返回了空回答: "The model returned an empty reply.",
  播报音频为空或不完整: "The voice service returned incomplete audio.",
  未知服务: "Unknown service.",
  "每份 PDF 支持 1–6 页，请选取需要讨论的页面。":
    "Choose a PDF with 1–6 pages.",
  "PDF 页面尺寸无效。": "Invalid PDF page size.",
  "中文唤醒词需要 1 至 12 个汉字":
    "Use 1–12 characters for the Chinese wake word.",
  "英文唤醒词需要 1 至 5 个英文单词":
    "Use 1–5 words for the English wake word.",
  该唤醒词含有模型无法识别的读音:
    "The wake model does not recognize this pronunciation.",
  "唤醒模型词典中没有 {word}":
    "The wake model dictionary does not contain {word}.",
  采集进程启动失败: "Couldn’t start the capture process",
  无法控制麦克风: "Couldn’t control the microphone.",
  无法读取采集事件: "Couldn’t read capture events.",
  未知采集命令: "Unknown capture command.",
  采集失败: "Capture failed.",
  "初始化失败，请重新打开 StudyPal。":
    "Couldn’t start StudyPal. Please reopen the app.",
  "附件目前只保存在本次窗口内。":
    "Attachments are available in this window only.",
  无法读取文件: "Couldn’t read the file.",
  "单个附件最大为 10 MB": "Each attachment can be up to 10 MB.",
  "文本附件需要 1–40000 字": "Text files must contain 1–40,000 characters.",
  "支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件":
    "Choose a JPG, PNG, WebP, PDF, or UTF-8 text file.",
  "查看附件 {name}": "View attachment {name}",
  本机附件暂不可用: "This attachment is unavailable on this device.",
  "移除{name}": "Remove {name}",
  "每条消息最多 6 个附件": "You can attach up to six files per message.",
  "请减少本轮图片或 PDF 页数": "Please attach fewer images or PDF pages.",
  小派老师: "Pal tutor",
  仅提示: "Hints only",
  仅找错: "Find mistakes only",
  给答案: "Give the answer",
  教学: "Teach",
  复习: "Review",
  "请输入名称。": "Enter a name.",
  新增辅导配置: "Add tutor profile",
  "已有同名配置。": "A profile with this name already exists.",
  无法读取系统提示词: "Couldn’t load the system prompt.",
  "{name}（已选）": "{name} (selected)",
  "正在连接…": "Connecting…",
  "服务已响应，连接成功。": "Connected successfully.",
  "正在合成试听…": "Preparing voice preview…",
  正在试听: "Playing preview",
  试听结束: "Preview finished",
  "（服务内置）": " (built-in)",
  "由 DeepSeek 语音服务提供": "Provided by DeepSeek",
  服务的模型标识: "Service model ID",
  隐藏密钥: "Hide key",
  "请输入有效的 HTTPS Base URL。本机服务也可使用 HTTP。":
    "Enter a valid HTTPS base URL. Local services can also use HTTP.",
  "请填写模型名称。": "Enter a model name.",
  "请填写系统提示词。": "Enter a system prompt.",
  "请填写音色 ID。": "Enter a voice ID.",
  "中文唤醒词用 1–12 个汉字，英文用 1–5 个单词。":
    "Use 1–12 Chinese characters or 1–5 English words for a wake word.",
  聆听中: "Listening",
  停止聆听并识别: "Stop listening and transcribe",
  回答后自动聆听追问: "Listen for a follow-up after each reply",
  "本机存储不可用，本次对话仍可查看。":
    "Local storage is unavailable. This chat is still open.",
  设置已保存: "Settings saved",
  "本机存储不可用，设置在本次打开期间有效。":
    "Local storage is unavailable. Changes apply to this session.",
  摄像头暂不可用: "Camera unavailable",
  摄像头已关闭: "Camera off",
  "正在准备纸面画面…": "Starting camera…",
  "可以开启摄像头，或使用示例题面。":
    "Turn on your camera or open the sample worksheet.",
  关闭摄像头: "Turn camera off",
  关闭麦克风: "Mute mic",
  正在切换摄像头: "Switching camera",
  正在切换麦克风: "Switching mic",
  "麦克风已开启 · {name}": "Mic on · {name}",
  麦克风不可用: "Microphone unavailable",
  正在打开麦克风: "Starting microphone",
  麦克风已关闭: "Microphone off",
  "正在连接学习设备…": "Connecting to your devices…",
  纸上学习: "Desk session",
  "实时学习已结束 · {time}": "Study session ended · {time}",
  "开始对话后，会在这里找到记录。": "Your chats will appear here.",
  今天: "Today",
  昨天: "Yesterday",
  更早: "Earlier",
  "{name}的操作": "Actions for {name}",
  重命名: "Rename",
  重命名对话: "Rename chat",
  "找不到这条对话。": "This chat is no longer available.",
  "保存失败，请重试。": "Couldn’t save. Try again.",
  删除对话: "Delete chat",
  "删除失败，请重试。": "Couldn’t delete this chat. Try again.",
  附件清理失败: "Couldn’t remove the attachments.",
  "指着题目说「{wake}」，也可以在下方输入问题。":
    "Point to your work and say “{wake}”, or type your question below.",
  小派: "Pal",
  "小派正在想…": "Pal is thinking…",
  小派正在讲解: "Pal is speaking",
  "可以直接追问，或继续做题。": "Ask a follow-up or keep working.",
  可以继续输入问题: "Ready for another question",
  "请看一下我上传的材料。": "Please take a look at my attachments.",
  正在思考: "Thinking",
  正在转写: "Transcribing",
  正在看题: "Reading your work",
  "本轮纸面.jpg": "Worksheet.jpg",
  "指尖局部.jpg": "Fingertip crop.jpg",
  "没有听清问题，可以再叫我。": "I didn’t catch that. You can call me again.",
  找不到所选麦克风: "The selected microphone is unavailable.",
  摄像头连接已断开: "The camera was disconnected.",
  会话已结束: "The session has ended.",
  采集进程已退出: "The capture process has stopped.",
  服务地址无效: "Invalid service endpoint.",
  "远程服务需要 HTTPS 地址": "Use HTTPS for remote services.",
  "请配置 DeepSeek API Key": "Set a DeepSeek API key.",
  "请填写豆包语音 API Key": "Enter a Doubao Speech API key.",
  豆包识别响应缺少状态码: "Doubao returned no recognition status code.",
  语音识别响应缺少文本字段: "The recognition service returned no transcript field.",
  语音识别未能转写测试语音: "The recognizer returned an empty transcript for the test recording.",
  语音合成未返回音频: "The speech service did not return audio.",
  百炼语音合成失败: "Model Studio could not synthesize the speech.",
  百炼语音合成连接提前结束: "Model Studio disconnected before synthesis finished.",
  豆包语音合成连接提前结束: "Doubao disconnected before synthesis finished.",
  豆包音频分片过大: "Doubao returned an oversized audio chunk.",
  豆包音频分片为空: "Doubao returned an empty audio chunk.",
  "PDF 最大为 10 MB": "PDFs can be up to 10 MB.",
  文件内容无效: "Invalid file contents.",
  图片格式无效: "Invalid image format.",
  仅支持网页链接: "Only web links are supported.",
  无法打开系统浏览器: "Couldn’t open the system browser.",
  链接格式无效: "Invalid link.",
  附件为空: "The attachment is empty.",
  "图片总量过大，请减少附件": "Images exceed the attachment limit.",
  附件名称或文本过长: "The attachment name or text is too long.",
  "服务地址不能包含凭据、查询或片段":
    "Service addresses cannot contain credentials, a query, or a fragment.",
};
Object.assign(english, {
  调整画面与对话宽度: "Resize camera and chat panes",
  回复选项: "Reply options",
  查看耗时: "View timing",
  回复耗时: "Reply timing",
  关闭: "Close",
  句尾判定: "Speech endpoint",
  首条字幕: "First caption",
  预计起声: "Estimated audio start",
  生成完成: "Generation complete",
  此回复没有耗时记录: "No timing was recorded for this reply.",
});
const isMac = navigator.platform.startsWith("Mac");
Object.assign(english, {
  "macOS 桌面版": "macOS desktop",
  "默认使用 DeepSeek。保存设置后，密钥将按服务保存在 macOS 钥匙串中。": "DeepSeek is the default. Saving settings stores each service’s key in the macOS Keychain.",
  "安装包已验证。安装后会重新打开 StudyPal。": "The update has been verified. StudyPal will reopen after installation.",
  "请在系统设置 → 隐私与安全性 → 摄像头中允许 StudyPal。": "Allow StudyPal under System Settings → Privacy & Security → Camera.",
  "请在系统设置 → 隐私与安全性 → 麦克风中允许 StudyPal。": "Allow StudyPal under System Settings → Privacy & Security → Microphone.",
  "麦克风连接已断开，请重新选择设备。": "The microphone was disconnected. Select an input device again.",
  "无法列出摄像头": "Could not list cameras.",
  "无法打开摄像头": "Could not open the camera.",
  "找不到所选摄像头": "The selected camera is unavailable.",
  "安装包缺少推理运行库": "The inference runtime is missing from the app bundle.",
  "PDF 页面读取不完整": "The PDF page could not be read completely.",
  "PDF 页面尺寸无效": "Invalid PDF page size.",
});
const platformCopy = isMac ? {
  "Windows 桌面版": "macOS 桌面版",
  "默认使用 DeepSeek。保存设置后，密钥将按服务保存在 Windows 凭据管理器中。": "默认使用 DeepSeek。保存设置后，密钥将按服务保存在 macOS 钥匙串中。",
} : {};
let uiLanguage = "zh-CN";
function tr(key, values) {
  key = platformCopy[key] || key;
  const text =
    uiLanguage === "en" && Object.hasOwn(english, key) ? english[key] : key;
  return values
    ? text.replace(/\{(\w+)\}/g, (token, name) => values[name] ?? token)
    : text;
}
function uiError(error) {
  const text = String(error);
  if (uiLanguage !== "en") return text;
  const doubaoError = /^豆包语音(识别|合成)失败（(.+)）$/.exec(text);
  if (doubaoError) return "Doubao " + (doubaoError[1] === "识别" ? "recognition" : "synthesis") + " failed (" + doubaoError[2] + ").";
  const service =
    /^(语音识别|语音合成|看题答疑|对话模型)(连接失败|返回 HTTP \d+)(.*)$/.exec(
      text,
    );
  if (service)
    return (
      tr(service[1]) +
      (service[2] === "连接失败"
        ? " connection failed"
        : " returned " + service[2].slice(3)) +
      service[3]
    );
  const missing = /^唤醒模型词典中没有 (.+)$/.exec(text);
  if (missing) return tr("唤醒模型词典中没有 {word}", { word: missing[1] });
  const asset = /^唤醒模型缺少 (.+)$/.exec(text);
  if (asset) return tr("唤醒模型缺少 {name}", { name: asset[1] });
  const detail = /^(.+?)[：:]\s*(.+)$/s.exec(text);
  if (detail && Object.hasOwn(english, detail[1]))
    return tr(detail[1]) + " — " + detail[2];
  return tr(text);
}
// Bind only the original interface copy. Messages, user names, prompts and device
// names are content and never pass through the static translation layer.
const staticCopy = [];
const sourceText = (text) => text.trim().replace(/\s+/g, " ");
const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
for (let node = walker.nextNode(); node; node = walker.nextNode()) {
  const key = sourceText(node.data);
  if (!Object.hasOwn(english, key)) continue;
  const prefix = node.data.match(/^\s*/)[0],
    suffix = node.data.match(/\s*$/)[0];
  staticCopy.push(() => {
    if (node.isConnected) node.data = prefix + tr(key) + suffix;
  });
}
for (const attr of [
  "aria-label",
  "alt",
  "title",
  "placeholder",
]) {
  for (const element of document.querySelectorAll("[" + attr + "]")) {
    const key = element.getAttribute(attr);
    if (Object.hasOwn(english, key))
      staticCopy.push(() => element.setAttribute(attr, tr(key)));
  }
}
function setLanguage(language) {
  uiLanguage = language === "en" ? "en" : "zh-CN";
  document.documentElement.lang = uiLanguage;
  for (const apply of staticCopy) apply();
  for (const select of document.querySelectorAll("md-outlined-select")) {
    const option = select.options?.find((o) => o.value === select.value);
    if (option) select.displayText = option.textContent.trim();
  }
  window.dispatchEvent(new Event("studypal-language"));
}
try {
  setLanguage(
    JSON.parse(localStorage.getItem("studypal.desktop.prefs"))?.language,
  );
} catch {
  setLanguage("zh-CN");
}
