// Calls of Windows that the test program makes only there. The Linux linker wants to find them all the same.
#ifndef _WIN32
#include <stdlib.h>
#define NOT_HERE(name) long name(void) { abort(); }
NOT_HERE(DwmGetWindowAttribute)
NOT_HERE(GetWindowDisplayAffinity)
NOT_HERE(IsZoomed)
NOT_HERE(GetProcAddress)
NOT_HERE(VirtualProtect)
NOT_HERE(GetWindowThreadProcessId)
NOT_HERE(GetGUIThreadInfo)
#endif
