#ifndef _WIN32
#include <stdlib.h>
#define NOT_HERE(name) long name(void) { abort(); }
NOT_HERE(DwmGetWindowAttribute)
NOT_HERE(GetWindowDisplayAffinity)
NOT_HERE(IsZoomed)
NOT_HERE(GetWindowThreadProcessId)
NOT_HERE(GetGUIThreadInfo)
#endif
