const rows = [...document.querySelectorAll('[data-message]')]
const articles = [...document.querySelectorAll('.reader article')]

function selectMessage(id) {
  for (const article of articles) article.hidden = article.id !== id
  for (const row of rows) {
    if (row.dataset.message === id) row.setAttribute('aria-current', 'true')
    else row.removeAttribute('aria-current')
  }
}

function showFromLocation() {
  const target = articles.find(article => '#' + article.id === location.hash)
  selectMessage(target?.id ?? articles[0].id)
}

showFromLocation()
window.addEventListener('hashchange', showFromLocation)
for (const row of rows) {
  row.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    event.preventDefault()
    const id = row.dataset.message
    if (location.hash !== row.hash) history.pushState(null, '', row.hash)
    selectMessage(id)
    const article = document.getElementById(id)
    article.focus({ preventScroll: true })
    if (matchMedia('(max-width: 650px)').matches) article.scrollIntoView({ block: 'nearest' })
  })
}
