/** Where the examples' specs click an element: the centre of its box, in whole pixels. */
export function centre(element: Element): { x: number; y: number } {
  const r = element.getBoundingClientRect();
  return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
}
