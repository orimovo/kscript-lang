# The sign-in provider: what was decided

The user decided on 28 December to build an OpenID Connect provider now, outside 0.20.0, replacing the earlier "later". The package was to stay off the main branch of kscript-libraries until its security review. It was reviewed, and pull request 448 merged on 29 December. It is not released yet.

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
| Sign-out | An end-session address that returns only to a registered address and takes no `id_token_hint`. Applications are not told |
| Account deletion | Collect exports first, an active subscription blocks, notices are retried for seven days |

Settled with the reviewer:

- A refresh grant ends with its consent, also for a trusted application, and after 30 days without use.
- A reused refresh token ends the grant, with no grace time. When an answer was lost the person signs in again.
- Signing out of the session a grant came from ends its tokens. A session that only runs out does not: the default session is an hour, so a refresh token would otherwise be of little use. The user has not been asked about this.
- A trusted application is listed among the connected ones and can be disconnected. The next sign-in admits it again without asking.
- A grant never gets more scopes than were consented to, and belongs to one application.

On the end-session address the user was asked again and chose to keep it without an `id_token_hint`: it only chooses where to return, from the registered list, and an application sends `client_id`. This amends the recommendation first accepted.

## Settled while building

- An application may not be asked, or may not answer: the person's deletion of the account is then refused, as for an active subscription. Disconnecting the application is the way past it, and the page that offers that should say that a running subscription is skipped too.
- Deletion by the application's own code asks nobody.
- A disconnected application, or one whose consent ran out, is neither asked nor told. Whether disconnected ones should be told of a deletion was put to the user and no answer is recorded here.
- The first release is experimental. Known limits: no sessions in Redis; no `id_token_hint`; `prompt=login` and a small `max_age` accept a sign-in up to 60 seconds old; wrong client secrets are counted by each service process alone.
