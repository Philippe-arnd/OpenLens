# Record of processing: template

*A starting point for the record of processing activities (GDPR art. 30) of a site measured with OpenLens. It is not legal advice: adapt every line to your situation, and keep the profile you chose in [privacy.md](privacy.md#profiles) in mind.*

| Field | What to write |
|---|---|
| **Processing** | Product analytics of `<your app>`: which features are used, by which roles, after which release. |
| **Controller** | `<your organisation, address, contact>` |
| **DPO** | `<name and contact, if you have one>` |
| **Purposes** | Measuring use of the application to improve it; detecting errors and regressions; (Full profile, and people who chose detail in Anonymous by default) understanding problems by watching masked session recordings. |
| **Legal basis** | Exempt profile: audience measurement exempt from consent, if its conditions hold (privacy.md). Anonymous by default: as your counsel decides for the anonymous part, the person's own choice in the app for the detailed part. Standard and Full: consent, or legitimate interest after a balancing test, as your counsel decides. |
| **People concerned** | Visitors and users of `<your app>`. |
| **Data** | Event names, pseudonymous ids (a daily hash in the Exempt and Anonymous by default profiles), session ids, times, page paths without query strings (except `utm_*`, `ref`, `gclid`), features, role/account/plan if you send them (never for people measured anonymously), country, device class, browser and OS, referrer host. Full profile and people who chose detail: masked session recordings. If you collect them: feedback and mood-check texts users write, what they searched when nothing was found, and what your agents record from calls, emails and support threads. Never: IP addresses, raw user agents, input values. |
| **Recipients** | Your team (dashboard roles: admin, viewer). If Ask is on: the model provider you configured (aggregates only, unless person-level detail is allowed). If feedback themes are on: the same provider, for feedback texts without who wrote them. If the S3 copy is on: your storage provider. |
| **Transfers outside the EU** | None by OpenLens itself. Check your host, your S3 provider and, if Ask or feedback themes are on, your model provider. |
| **Retention** | Events 400 days, recordings 30 days after their last chunk, feedback, mood-check, recorded conversation and search texts 90 days, uptime checks 7 days (fixed, D-015, D-116); backups as you schedule them. |
| **Security** | Self-hosted on `<your server>`; HTTPS; dashboard access by signed sessions and roles; secrets sealed; audit log of admin actions; backups as you schedule them. |
| **Rights** | Access: export from a person's profile. Erasure: *Forget this person*, or a call from your app's server when someone deletes their account or goes back to anonymous measurement. Objection: Do Not Track / Global Privacy Control are honoured, and `setConsent(false)` stops sending and removes what the SDK kept in the browser. |
