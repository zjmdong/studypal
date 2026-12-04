import MarkdownIt from "markdown-it";
import katex from "katex";
import "katex/contrib/mhchem";
import texmath from "markdown-it-texmath";

const parser = new MarkdownIt({ html: false, breaks: true, linkify: false })
  .disable("image")
  .use(texmath, {
    engine: katex,
    delimiters: ["brackets", "dollars"],
    katexOptions: { trust: false, maxExpand: 500, maxSize: 16 },
  });
window.renderRichText = (node, source) => {
  node.innerHTML = parser.render(source);
};
