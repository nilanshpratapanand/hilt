# Multipart RAR reproduction

On Windows, HatchZip 0.1.10 verified all 10 entries in the reported Kulebra download. The four local volumes measured 524288000, 524288000, 524288000 and 46566513 bytes. All four began with the RAR signature. The failing historical bytes were unavailable.

In a temporary directory, copy part 3, link the three unchanged volumes, truncate the copy by 10240 bytes and run hatchzip test against part 1. HatchZip exits 4 and identifies part 3 with "a header's data runs past the end of the volume". The previous IDM completion predicate accepts this set after two unchanged, nonzero size observations. An in-progress final copy could therefore pass the predicate even though the extractor cannot read it.

| Candidate | Observation before the fix |
|---|---|
| HTML payload | The probe checked text/html, but the actual transfer had no equivalent guard. The current volumes contain RAR signatures. |
| Legacy resolver miss | A missed window.open fell back to a webview. A miss alone did not write a file. |
| Early EOF | IDM never compared the final file with remote length. |
| Duplicate resolved URL | Distinct indices could share a resolved URL. The current archive verifies. |
| Filename collision | The first part ignored fragments. The queue rejected duplicate Windows names, but probe-time renaming could break a volume sequence. |
| IDM response or headers | IDM's CLI did not expose the final response to Hilt. |
| Rate limiting | IDM received the whole mirror at once. Historical HTTP status is unknown. |
| Writers still active | Stable size was the only completion signal. |
| Disk error | Engine exit errors propagated, but polling IDM output did not surface writer failures. |
