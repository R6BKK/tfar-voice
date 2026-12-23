#include "script_version.hpp"

class CfgPatches {
    class tfar_voice_main {
        name = "TFAR Voice";
        units[] = {};
        weapons[] = {};
        requiredVersion = 2.18;
        requiredAddons[] = {"cba_main", "cba_xeh", "cba_settings", "cba_keybinding", "tfar_core", "tfar_antennas"};
        author = "TFAR Voice";
        version = "2.0.1";
        versionStr = "2.0.1";
        versionAr[] = {MAJOR, MINOR, PATCH};
    };
};

class CfgMods {
    class tfar_voice {
        dir = "@tfar_voice";
        name = "TFAR Voice";
        picture = "";
        hideName = 0;
        hidePicture = 1;
        actionName = "";
        action = "";
        description = "Voice for TFAR without TeamSpeak: players run the program TFAR Voice.exe instead.";
    };
};

class Extended_PreStart_EventHandlers {
    class tfar_voice_main {
        init = "call compileScript ['\z\tfar_voice\addons\main\XEH_preStart.sqf']";
    };
};

class Extended_PreInit_EventHandlers {
    class tfar_voice_main {
        init = "call compileScript ['\z\tfar_voice\addons\main\XEH_preInit.sqf']";
        disableModuload = 1;
    };
};

class Extended_PostInit_EventHandlers {
    class tfar_voice_main {
        init = "call compileScript ['\z\tfar_voice\addons\main\XEH_postInit.sqf']";
        disableModuload = 1;
    };
};
