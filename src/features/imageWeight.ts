export const HEAVY_IMAGE_SHARE = 0.6;

type Size = { width: number; height: number };

const area = ({ width, height }: Size) => width * height;

export function imageShare(document: Document) {
  const pictures = Array.from(document.images).reduce(
    (sum, image) => sum + area(image.getBoundingClientRect()),
    0,
  );
  if (pictures === 0) return 0;
  const walker = document.createTreeWalker(document.body, 4);
  const range = document.createRange();
  let words = 0;
  while (walker.nextNode()) {
    const node = walker.currentNode;
    if (!node.textContent?.trim() || node.parentElement?.closest("style,script,title")) continue;
    range.selectNodeContents(node);
    for (const rect of Array.from(range.getClientRects?.() ?? [])) words += area(rect);
  }
  return pictures / (pictures + words);
}

export function measureImageShare(html: string, onShare: (share: number) => void) {
  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "allow-same-origin");
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  frame.style.cssText =
    "position:fixed;left:-10000px;top:0;width:600px;height:800px;visibility:hidden";
  frame.onload = () => {
    if (frame.contentDocument?.body) onShare(imageShare(frame.contentDocument));
    frame.remove();
  };
  frame.srcdoc = html;
  document.body.append(frame);
  return () => frame.remove();
}
