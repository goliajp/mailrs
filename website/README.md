# Hosting the Mailrs public website

The static site contains the product overview, mail app setup guide and self-host installation guide. Its sign-in links open the hosted Mailrs web client.

## Deploy a release

Choose a tag on the [Mailrs releases page](https://github.com/goliajp/mailrs/releases) that includes both `mailrs-website-VERSION.tar.gz` and `mailrs-website-VERSION.tar.gz.sha256`. Download both files into an empty directory, then run the following commands there on Linux with Bash. A checksum mismatch stops extraction.

```bash
set -e
archives=(mailrs-website-*.tar.gz)
test "${#archives[@]}" -eq 1
archive="${archives[0]}"
sha256sum "$archive" | cmp - "$archive.sha256"
mkdir site
tar -xzf "$archive" -C site
```

Publish the contents of `site/` together on an HTTPS static host with `index.html` as the directory index. Open the home page, follow the setup and installation links, and confirm the style sheet and scripts load. Keep the previous release directory until these checks pass. To roll back, point the host at that directory again.

To preview the same files locally, run `python3 -m http.server 8000 --bind 127.0.0.1 --directory site` and open `http://127.0.0.1:8000/`. When working from a source checkout, use `website/dist` as the directory.
