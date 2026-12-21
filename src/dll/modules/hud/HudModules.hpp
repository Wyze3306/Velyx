#pragma once

namespace velyx {

class ModuleManager;

void registerHudModules(ModuleManager& manager);
void registerOverlayModules(ModuleManager& manager);

// Whether the HUD editor is open. An element that is only there at times shows a sample
// of itself then, or there would be nothing to take hold of.
[[nodiscard]] bool placingHud();

}
