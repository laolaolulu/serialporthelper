#include "../include/com_virtual.h"

int main(void)
{
    COM_VIRTUAL_FRAME_HEADER header = {0};
    return sizeof(header) == 40 ? 0 : 1;
}
