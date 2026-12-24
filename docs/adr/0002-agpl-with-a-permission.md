# License the whole repository under the AGPL, with a permission

Creolabs publishes Mayoli as open source. The whole repository, drawings and logo included, is under AGPL-3.0-or-later instead of GPL-3.0, because someone may host a changed server one day and parents must be able to see what it changed. A permission under section 7 covers Espressif's closed radio libraries and the app stores, because without it nobody but Creolabs could share a built firmware or publish a phone app.

## Considered Options

- **GPL-3.0 for everything**: a company could host a changed version and publish nothing.
- **AGPL-3.0 for the server only**: the server is a library inside the apps, so the line would not hold.
- **A permission for every chip maker and every store**: Creolabs can widen the permission later, but it cannot take a published one back.
- **A contributor agreement**: Creolabs needs no right that other people do not have.
- **A reserved folder for the logo**: other people would need replacement files to build Mayoli.
- **CC BY-SA 4.0 for the drawings**: it forbids extra limits, such as those of TestFlight, on other people's drawings.

## Consequences

- The firmware, the phone apps and the crates that they share contain no GPL or AGPL code from other people, because only its owners could add this permission to it. The desktop app may contain such code.
- Code and drawings from other people wait until V1 is done. Then one sentence gives them the same license and permission, and lets Creolabs add other radio libraries and app stores. After the first contribution, Creolabs can change nothing else alone.
