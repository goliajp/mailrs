// The web client has its own tags. Only offer a complete, stable server kit.
(async () => {
  const releases = 'https://github.com/goliajp/mailrs/releases';
  const slot = document.getElementById('release-download');
  const link = (label, href) => {
    const a = document.createElement('a');
    a.textContent = label;
    a.href = href;
    return a;
  };

  try {
    const response = await fetch('https://api.github.com/repos/goliajp/mailrs/releases/latest', {
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
    });
    if (!response.ok) return;
    const release = await response.json();
    const version = /^v(\d+\.\d+\.\d+)$/.exec(release.tag_name)?.[1];
    const archive = `mailrs-self-host-${version}.tar.gz`;
    const base = `${releases}/download/v${version}/`;
    const available = name => release.assets.some(asset =>
      asset.name === name && asset.state === 'uploaded' && asset.size > 0 &&
      asset.browser_download_url === base + name);
    if (!version || release.draft || release.prerelease ||
        !available(archive) || !available(archive + '.sha256')) {
      slot.replaceChildren('The latest release has no self-host installation kit. ',
        link('Browse all releases', releases), '.');
      return;
    }
    slot.replaceChildren(link(`Download Mailrs ${version}`, base + archive),
      ' and its ', link('SHA-256 checksum', base + archive + '.sha256'), '.');
  } catch {
    // The static release link also works without JavaScript or GitHub API access.
  }
})();
