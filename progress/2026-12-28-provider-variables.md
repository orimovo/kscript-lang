# Variables that a provider gets (10-025 and 15-063, host part)

`passVariables` in a provider's `kscript-services.json` names variables that the host gives the provider. See [security](../docs/security.md#variables-that-a-provider-gets). Built programs do the same.

Not done: the provider does not read `REDIS_URL` yet. kscript-libraries has to accept `passVariables` and a Redis address from a variable. Until then both rows stay partly done.

Checked on Linux: `tests/service_variables.rs`. Not run on macOS or Windows.

Size on Linux x64: the production command is unchanged, the host command grows by 10,688 bytes (5,104,480 to 5,115,168) and a built program that uses a provider by 6,544 bytes (1,037,392 to 1,043,936).
