// Runs in an opaque-origin sandbox. Only the parent receives the layout result.
async function draw() {
  const diagram = document.getElementById('diagram')
  const source = document.getElementById('source').textContent
  const report = (result) => parent.postMessage({ type: 'mailrs-diagram', ...result }, '*')
  try {
    const engine = globalThis.mermaid
    engine.initialize({
      htmlLabels: false,
      maxEdges: 500,
      maxTextSize: 50000,
      securityLevel: 'strict',
      startOnLoad: false,
      suppressErrorRendering: true,
      theme: document.documentElement.dataset.mode === 'dark' ? 'dark' : 'neutral',
    })
    const { svg } = await engine.render('drawing', source)
    diagram.innerHTML = svg
    const resize = () => report({ height: Math.ceil(diagram.getBoundingClientRect().height) })
    new ResizeObserver(resize).observe(diagram)
    resize()
  } catch {
    report({ error: true })
  }
}
document.addEventListener('click', (event) => event.preventDefault(), true)
void draw()
