// What kind of program this is for Windows: one with windows of its own and no console. Else Windows starts a console before `main`, which takes its time and is seen (e2e: no-console).
// It begins as every C program does. Whoever starts it with handles for its words still reads them, as `battleplan-cli` does.
__asm__(".section .drectve,\"yni\"\n.ascii \" /SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup \"\n.text\n");

// A C file has to hold something.
extern const char battleplan_has_windows;
const char battleplan_has_windows = 1;
