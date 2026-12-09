# Downloads

Hilt has a download manager in the Downloads tab. You add source feeds yourself (Sources, then Import JSON). Only download things you have the right to.

## Multipart downloads

In a source feed, put the ordered URLs for a complete archive in one array inside `uriGroups`. Each group is a separate download option. Choose **Download all** to queue the group as one job.

```json
{
  "name": "Example publisher",
  "downloads": [{
    "title": "Example game",
    "uriGroups": [[
      "https://example.org/game.part1.rar",
      "https://example.org/game.part2.rar"
    ]]
  }]
}
```

If a source supplies only a release page, choose **Open page**. When Hilt detects a named set of archive parts on the opened page, it shows the set in Downloads. Review the parts and extras, then choose **Download all**.

## My Abandonware downloads

In Downloads, open Sources, choose **Import JSON**, and select [MyAbandonware.json](optional-sources/MyAbandonware.json). The first import reads the site's paginated Windows catalog. **Update all** refreshes the index.

Search for a title and choose **Download**. Hilt opens its game page, selects the Windows package and passes the resulting file to the download queue. When the site lists multiple versions, Hilt prefers a uniquely labeled **RIP Version**. Use **Choose source** and **Open page** to select a different edition or resolve an ambiguous listing. Extras such as manuals are outside the automatic selection.

Portable Windows ZIPs use the existing extraction and Library registration flow. The **Guided** and **Silent** settings apply to supported installers. Disc images and packages without a recognizable Windows executable can need manual setup.

