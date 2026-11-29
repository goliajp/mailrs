// Separate web releases can appear ahead of the latest server release.
(async function loadRelease(manualInstructions) {
  const releases = 'https://github.com/goliajp/mailrs/releases';
  const api = 'https://api.github.com/repos/goliajp/mailrs/releases';
  const slot = document.getElementById('release-download');
  manualInstructions ??= Array.from(slot.querySelectorAll("ul, ul + p"));
  const serverVersion = release => !release.draft && !release.prerelease &&
    /^v(\d+\.\d+\.\d+)$/.exec(release.tag_name)?.[1];
  const link = (label, href) => {
    const a = document.createElement('a');
    a.textContent = label;
    a.href = href;
    return a;
  };
  function showAvailability(message, releaseLink) {
    const status = document.createElement('span');
    status.textContent = message;
    status.className = 'kit-status';
    slot.className = 'kit-links';
    slot.replaceChildren(status, releaseLink, link('Sign in to webmail', 'https://mail.golia.ai/'));
    const preparation = document.getElementById('kit-preparation');
    const details = document.createElement('details');
    const summary = document.createElement('summary');
    summary.textContent = 'Use a kit you already downloaded';
    preparation.before(details);
    details.append(summary, preparation);
    const notice = document.createElement('p');
    notice.append('For a new installation, check ', link('Mailrs releases', releases),
      ' for a stable server version with both the installation archive and its SHA-256 checksum.');
    details.before(notice);
  }
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 10000);
  const request = url => fetch(url, {
    credentials: 'omit', referrerPolicy: 'no-referrer', signal: controller.signal,
  });

  async function latestServer() {
    const latest = await request(api + '/latest');
    if (latest.ok) {
      const release = await latest.json();
      if (serverVersion(release)) return release;
    } else if (latest.status !== 404) {
      throw new Error('Release catalog unavailable');
    }

    for (let page = 1; ; page++) {
      const response = await request(api + '?per_page=20&page=' + page);
      if (!response.ok) throw new Error('Release catalog unavailable');
      const entries = await response.json();
      const server = entries.find(serverVersion);
      if (server) return server;
      if (entries.length < 20) return null;
    }
  }

  let retryHadFocus = false;
  try {
    const release = await latestServer();
    retryHadFocus = document.activeElement === slot.querySelector('button');
    if (!release) {
      showAvailability('No stable server release is available.', link('Browse releases', releases));
      return;
    }
    const version = serverVersion(release);
    const archive = `mailrs-self-host-${version}.tar.gz`;
    const base = `${releases}/download/v${version}/`;
    const available = name => release.assets.some(asset =>
      asset.name === name && asset.state === 'uploaded' && asset.size > 0 &&
      asset.browser_download_url === base + name);
    const hasArchive = available(archive);
    if (!hasArchive || !available(archive + '.sha256')) {
      const message = hasArchive
        ? `The SHA-256 checksum for Mailrs ${version} is unavailable. Wait for it before installing.`
        : `The installation archive for Mailrs ${version} is unavailable.`;
      showAvailability(message, link('View the server release', releases + '/tag/v' + version));
      return;
    }
    document.getElementById('release-fetch').textContent =
      [`base=${releases}/download/v${version}`,
        `file=${archive}`,
        'curl -fLO "$base/$file" &&',
        '  curl -fLO "$base/$file.sha256"'].join('\n');
    document.getElementById('server-download').hidden = false;
    document.getElementById('release-unpack').textContent =
      [`kit=mailrs-self-host-${version}`,
        'sha256sum "$kit.tar.gz" |',
        '  cmp - "$kit.tar.gz.sha256" &&',
        '  tar -xzf "$kit.tar.gz" &&',
        '  cd "$kit/deploy/self-host"'].join('\n');
    const guide = `https://github.com/goliajp/mailrs/blob/v${version}/deploy/self-host/README.md`;
    document.getElementById('release-delivery-guide').replaceChildren(
      link(`mailbox delivery checks for Mailrs ${version}`, guide + '#create-and-check-a-mailbox'));
    document.getElementById('release-recovery-guide').replaceChildren(
      ' ', link(`Read the Mailrs ${version} recovery guide`, guide + '#backup-and-recovery'), '.');
    const upgradeGuide = link(`“Upgrade and roll back” for Mailrs ${version}`,
      guide + '#upgrade-and-roll-back');
    document.getElementById('release-upgrade-guide').replaceChildren(upgradeGuide);
    const download = link(`Download Mailrs ${version}`, base + archive);
    download.className = 'button';
    slot.className = 'kit-links';
    slot.replaceChildren(download, link('SHA-256 checksum', base + archive + '.sha256'),
      link('Installation guide', guide));
  } catch {
    const pendingRetry = slot.querySelector('button[aria-disabled="true"]');
    if (pendingRetry) {
      pendingRetry.removeAttribute('aria-disabled');
      pendingRetry.textContent = 'Try again';
      return;
    }
    const status = document.createElement('span');
    status.className = 'kit-status';
    status.textContent = 'Couldn’t check the latest installation kit.';
    const retry = document.createElement('button');
    retry.type = 'button';
    retry.textContent = 'Try again';
    retry.addEventListener('click', () => {
      if (retry.getAttribute('aria-disabled') === 'true') return;
      retry.setAttribute('aria-disabled', 'true');
      retry.textContent = 'Checking…';
      loadRelease(manualInstructions);
    });
    slot.className = 'kit-links';
    const manual = document.createElement('details');
    const summary = document.createElement('summary');
    summary.textContent = 'Files to find under Assets';
    manual.append(summary, ...manualInstructions);
    slot.replaceChildren(status, link('Browse releases', releases), retry, manual);
  } finally {
    clearTimeout(timeout);
    if (retryHadFocus) (slot.querySelector('button') || slot.querySelector('a'))?.focus();
  }
})();

// Keep the archive name and shell continuations intact when copying from a narrow screen.
for (const code of document.querySelectorAll('pre > code')) {
  const block = code.parentElement;
  const panel = document.createElement('div');
  panel.className = 'shell-example';
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = 'Copy';
  button.title = 'Copy commands to clipboard';
  button.setAttribute('aria-live', 'polite');
  block.before(panel);
  panel.append(button, block);
  let reset;
  button.addEventListener('click', async () => {
    clearTimeout(reset);
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied';
    } catch {
      const selection = window.getSelection();
      const range = document.createRange();
      range.selectNodeContents(code);
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = 'Selected · copy manually';
    }
    reset = setTimeout(() => { button.textContent = 'Copy'; }, 3000);
  });
}
