// Keep the visible digits centered independently of the smaller percent unit.
window.BadgeGlass = (() => {
  let context;
  function alignNumber(number) {
    if (!number) return;
    const label = number.parentElement;
    if (document.documentElement.dataset.theme !== 'liquid') {
      label.style.removeProperty('--ink-x');
      label.style.removeProperty('--ink-y');
      return;
    }
    context ||= document.createElement('canvas').getContext('2d');
    const style = getComputedStyle(number);
    context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    context.letterSpacing = style.letterSpacing === 'normal' ? '0px' : style.letterSpacing;
    const ink = context.measureText(number.textContent);
    const width = parseFloat(style.width);
    const height = parseFloat(style.lineHeight);
    const baseline = (height - ink.fontBoundingBoxAscent - ink.fontBoundingBoxDescent) / 2 + ink.fontBoundingBoxAscent;
    label.style.setProperty('--ink-x', `${width / 2 - (ink.actualBoundingBoxRight - ink.actualBoundingBoxLeft) / 2}px`);
    label.style.setProperty('--ink-y', `${height / 2 - baseline - (ink.actualBoundingBoxDescent - ink.actualBoundingBoxAscent) / 2}px`);
  }
  return { alignNumber };
})();
