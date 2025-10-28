#include <stdio.h>
#include <time.h>
#include <inttypes.h>

struct tm* GetTimeAndDate(unsigned long long milliseconds)
{
    time_t seconds = (time_t)(milliseconds/1000);
    //if ((unsigned long long)seconds*1000 == milliseconds){
    	//printf("Current local time and date: %s", asctime(info));
        return localtime(&seconds);
}





