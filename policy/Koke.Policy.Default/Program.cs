// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Defaults;
using Koke.Policy.Host;

// The default policy alone, as M2's sessions start it (scripts/policy-host.sh). The host that
// also builds a policy's source is Koke.Policy.Launcher. Both give the default package.
return await PolicyHost.RunAsync(new HostSetup("koke-policy-default", DefaultPolicy.Create) { DefaultPackage = DefaultEffects.Package });
