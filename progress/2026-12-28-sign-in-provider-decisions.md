# The sign-in provider: what was decided

The user decided on 28 December to build an OpenID Connect provider now, outside 0.20.0, replacing the earlier "later". The package stays off the main branch of kscript-libraries until its security review.

The user's answers: every recommendation below, and for the grants the second choice, rotating refresh tokens.

| Question | Answer |
| --- | --- |
| Where | Protocol and state in `kscript-services`, beside accounts. A thin library |
| Name | `kscript/oidc-provider` |
| Signing | ES256 only |
| Keys | PEM files named in the private services file, the current one and one more in the published set. A new key is printed to a file and takes effect at a restart |
| Applications | Listed in that file. No registration over the web |
| Application types | Confidential only, PKCE S256 required |
| Grants | Authorization code and rotating refresh tokens |
| Lifetimes | Code 60 seconds, once. Access and ID token 10 minutes. Pending request 10 minutes |
| Consent | Asked once for each application, kept a year at most, again for a new scope. A trusted application is not asked |
| Claims | `openid`, `profile`, `email`. The same `sub` for every application |
| Storage | The identity database |
| Pages | The application's own sign-in, a consent page it may replace, verified addresses only |
| `prompt`, `max_age`, `auth_time` | Supported |
| Sign-out | An end-session address that returns only to a registered address. Applications are not told |
| Account deletion | Collect exports first, an active subscription blocks, notices are retried for seven days |

Settled with the reviewer:

- A refresh grant ends with its consent, also for a trusted application, and after 30 days without use.
- A reused refresh token ends the grant, with no grace time. When an answer was lost the person signs in again.
- Signing out of the session a grant came from ends its tokens. A session that only runs out does not: the default session is an hour, so a refresh token would otherwise be of little use. The user has not been asked about this.
- A trusted application is listed among the connected ones and can be disconnected. The next sign-in admits it again without asking.
- A grant never gets more scopes than were consented to, and belongs to one application.

## Open

The recommendation the user accepted had the end-session address take an `id_token_hint`. The draft does not take one: the address only chooses where to return, from the registered list, and signing out is the application's own checked form. This has been put to the user and is not agreed.
