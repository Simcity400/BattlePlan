__asm__(".section .drectve,\"yni\"\n.ascii \" /SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup \"\n.text\n");

extern const char battleplan_has_windows;
const char battleplan_has_windows = 1;
