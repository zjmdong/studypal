"use strict";

// Each example is sent through the same attachment and tutoring flow as a
// student's own worksheet. The figures use mathematical notation in both locales.
const studyExamples = {
  algebra: {
    name: ["展开草稿", "Algebra working"],
    question: ["我把第一行展开成了第二行。圈出的这一项写对了吗？",
      "I expanded the first line into the second. Is the circled term correct?"],
  },
  motion: {
    name: ["速度时间图", "Velocity–time graph"],
    question: ["想求前 5 秒运动的路程。图中涂色的部分可以拆成哪两个图形？先帮我理清思路。",
      "I want the distance travelled in the first 5 seconds. Which two shapes make up the shaded region? Help me get started."],
  },
  triangle: {
    name: ["直角三角形练习", "Right triangle practice"],
    question: ["我想自己求图中的高 h。先提示我应该比较哪两个三角形，留给我来列比例式。",
      "I want to find the height h myself. Which two triangles should I compare? Let me set up the proportion."],
  },
  slope: {
    name: ["直线斜率练习", "Slope practice"],
    question: ["我想用图上的 A、B 两点求斜率。图中的两段虚线，哪一段表示横坐标的变化？先别算结果。",
      "I want to find the slope using A and B. Which dashed segment shows the change in x? Leave the calculation to me."],
  },
};

async function startExample(kind) {
  const input = id("prompt");
  const canStart = () => !live && !pending && !current.messages.length &&
    !draftFiles.length && !input.value.trim();
  if (!canStart() || importing) return;
  const key = kind === "practice"
    ? (loadLocal("lastPractice", "") === "triangle" ? "slope" : "triangle")
    : kind;
  const example = studyExamples[key];
  if (!example) return;
  const lang = uiLanguage === "en" ? 1 : 0;
  const generation = draftGeneration;
  let file;
  importing++;
  layout();
  try {
    const response = await fetch(`assets/examples/${key}.png`);
    if (!response.ok) throw Error();
    file = await prepareFile(new File([await response.blob()], example.name[lang] + ".png", {type: "image/png"}));
  } catch {
    if (generation === draftGeneration) toast("示例题图未能打开，请再试一次。");
  } finally {
    if (generation === draftGeneration) {
      importing--;
      layout();
    }
  }
  if (!file || generation !== draftGeneration || importing || !canStart()) return;
  if (kind === "practice") storeLocal("lastPractice", key);
  draftFiles.push(file);
  input.value = example.question[lang];
  paintDraft();
  submitChat();
  input.focus();
}
