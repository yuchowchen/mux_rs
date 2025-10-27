#include <arpa/inet.h>
#include <netinet/in.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <inttypes.h>
#include "Linuxtimestamp.h"
#include <pthread.h>
#include "Protocol.h"
#include <errno.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <math.h>

// add log files, write to log when errors appear 20180924

bool bData_ready = false;
uint32_t pack_cnt = 0;
struct Data *data;

pthread_mutex_t lock_x;

char ptr_read[DataLength];
char ptr_write[DataLength];

struct timespec delay;

uint64_t dwDateTime2;
uint64_t dwFrameNo2;

void *thr_func(void *arg)
{
    FILE *fdmux2 = NULL;
    fdmux2 = fopen("/home/super/mux3.log", "a");

    fprintf(fdmux2, "%s\n", "mux3.log record start...");
    fclose(fdmux2);

    time_t rawtime2;
    struct tm *rawtimeinfo2;

    // 20200404 print dc time in SHM

    bool printSHM = true;
    int SHM_i = 0;

    int SHM_j = 0;

    uint64_t SHMI_DCtime = 0;

    //

    for (;;)
    {
        fdmux2 = fopen("/home/super/mux3.log", "a");
        fprintf(fdmux2, "check point 01!\n");
        fclose(fdmux2);
        pthread_mutex_lock(&lock_x);
        fdmux2 = fopen("/home/super/mux3.log", "a");
        fprintf(fdmux2, "check point 02!\n");
        fclose(fdmux2);

        if (bData_ready)
        {
            fdmux2 = fopen("/home/super/mux3.log", "a");
            fprintf(fdmux2, "check point 03!\n");
            fclose(fdmux2);

            // bData is a flag to mark the memory data is ready to share
            bData_ready = false; // cycle time = 3 seconds every change of this bool variable.
            pthread_mutex_unlock(&lock_x);
            fdmux2 = fopen("/home/super/mux3.log", "a");
            fprintf(fdmux2, "check point 04!\n");
            fclose(fdmux2);

            sem_wait(&data->sem_write);
            fdmux2 = fopen("/home/super/mux3.log", "a");
            fprintf(fdmux2, "java allow me to write!\n");
            fclose(fdmux2);

            memcpy(&data->data, ptr_write, DataLength);

            data->sequence++;

            sem_post(&data->sem_read);
            fdmux2 = fopen("/home/super/mux3.log", "a");
            fprintf(fdmux2, "informe java to read!\n");
            fclose(fdmux2);

            fdmux2 = fopen("/home/super/mux3.log", "a");

            time(&rawtime2);
            rawtimeinfo2 = localtime(&rawtime2);

            fprintf(fdmux2, "%lu    ", (uint64_t)(data->sequence));
            fprintf(fdmux2, "Current time is %s\n", asctime(rawtimeinfo2));

            if (printSHM)
            {
                if (SHM_j <= 10)
                {
                    fprintf(fdmux2, "SHM_j is:%d \n", SHM_j);

                    for (SHM_i = 0; SHM_i < 500; SHM_i++)
                    {
                        memcpy(&SHMI_DCtime, &data->data[8 + SHM_i * 60200], 8);
                        fprintf(fdmux2, "SHM DCtime is:%lu nanoseconds\n", SHMI_DCtime);
                    }
                }
            }

            SHM_j++;

            fclose(fdmux2);

            struct stat st;
            stat("/home/super/mux3.log", &st);
            uint32_t size;
            size = st.st_size;

            if (size > 100000000) // 100M for test
            {
                remove("/home/super/mux3.log");
            };
        }
        else
            pthread_mutex_unlock(&lock_x);

        clock_nanosleep(CLOCK_MONOTONIC, 0, &delay, NULL);
    }
}

int main(int argc, char *argv[])
{

    time_t rawtime;
    struct tm *rawtimeinfo;

    time_t rawtime3;
    struct tm *rawtimeinfo3;

    time(&rawtime);
    rawtimeinfo = localtime(&rawtime);

    delay.tv_sec = 0;
    delay.tv_nsec = 500000000; // sleep for 500 ms

    struct timespec delay2;
    delay2.tv_sec = 0;
    delay2.tv_nsec = 500000000; // sleep for 500 ms

    // open and write to the log files mux_3.log
    FILE *fdmux = NULL;
    fdmux = fopen("/home/super/mux_3.log", "a");

    fprintf(fdmux, "%s\n", "mux_3.log receive start SW Version: V2023_0716_server_42_14_mux_3_test.c...");
    fprintf(fdmux, "Current time is %s\n", asctime(rawtimeinfo));
    fclose(fdmux);

    // open and write to the log files mux3_time_compare.log
    FILE *fdmux3 = NULL;

    // port to start the server on
    int SERVER_PORT = 31000; // mux3

    // socket address used for the server
    struct sockaddr_in server_address;
    memset(&server_address, 0, sizeof(server_address));
    server_address.sin_family = AF_INET;

    // htons: host to network short: transforms a value in host byte
    // ordering format to a short value in network byte ordering format
    server_address.sin_port = htons(SERVER_PORT);

    // htons: host to network long: same as htons but to long
    server_address.sin_addr.s_addr = htonl(INADDR_ANY);

    // create a UDP socket, creation returns -1 on failure
    int sock;
    if ((sock = socket(PF_INET, SOCK_DGRAM, 0)) < 0)
    {
        printf("MUX3 could not create socket\n");
        return 1;
    }

    // bind it to listen to the incoming connections on the created server
    // address, will return -1 on error
    if ((bind(sock, (struct sockaddr *)&server_address,
              sizeof(server_address))) < 0)
    {
        printf("MUX3 could not bind socket\n");
        return 1;
    }

    // socket address used to store client address
    struct sockaddr_in client_address, client_address2;
    memset(&client_address, 0, sizeof(client_address));
    memset(&client_address2, 0, sizeof(client_address2));
    int client_address_len = 0;
    int client_address_len2 = 0;
    uint32_t recvBufSize;

    int x = 1024 * 1024;
    if (setsockopt(sock, SOL_SOCKET, SO_RCVBUF, &x, sizeof(x)) == -1)
    {
        printf("MUX3 setsockopt failure\n");
    }
    else
    {
        printf("MUX3 setsockopt OK!\n");
    }

    int n = 0;
    uint64_t middlecalc;
    uint64_t packnum;

    uint64_t missedpack[2];
    uint64_t receivedpack[2];
    for (int p = 0; p < 2; p++)
    {
        missedpack[p] = 0;
        receivedpack[p] = 0;
    }

    uint64_t index_missed = 0;
    bool firstPack, first_missing;

    firstPack = true;
    first_missing = true;
    packnum = 0;
    middlecalc = 0;

    uint64_t dwDataTime;

    // thread to proceed received UDP packets

    pthread_t thread_id;

    // shared memory

    int fd = -1;

    while (fd == -1)
    {

        fd = shm_open(NAME, O_RDWR | O_CREAT, 0600); // 20230603 update for ubuntu 20.04 and 22.04

        // time delay 500ms in case of fd==-1 20200119

        clock_nanosleep(CLOCK_MONOTONIC, 0, &delay2, NULL);

        if (fd < 0 && errno != ENOENT)
        {
            perror("MUX3 shm_open()");
            return EXIT_FAILURE;
        }
    }

    ftruncate(fd, SIZE);

    data = (struct Data *)mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    data->sequence = 0;
    char buffer[600000];
    char buffer_send[16];
    int portnum, j;
    memset(buffer, 0, sizeof(buffer));
    memset(buffer_send, 0, sizeof(buffer_send));

    pthread_mutex_init(&lock_x, NULL); // intialize pthread mutex

    pthread_create(&thread_id, NULL, &thr_func, NULL);

    //-------------20200318 twincat frame time and Linux time sync----------------------
    uint64_t localDCtime = 0;
    uint64_t frameDCtime = 0;
    struct timespec tp; // local linux time
    int printcycle = 0;
    int64_t adjustTime = 0; // adjust twincat DC time
    int32_t deltDC[2] = {0, 0};
    int iterator = 0; // control deltDC
    int64_t dT = 0;   // nanoseconds time
    bool compare = true;
    //-----------------------------------------------------------------------------------

    //--------------20200403 test twincat DC time deviation-----------------------------------------

    bool print_DC5140_deviation = true;
    uint64_t frameDCtime5140[2] = {0, 0};
    uint64_t frameadjusttime5140[2] = {0, 0};

    int16_t i_DC5140 = 0;
    int16_t i_adjust5140 = 0;
    FILE *fdmux_dc5140 = NULL;
    // fdmux_dc = fopen("/home/super/mux3_dc.log", "a");
    uint64_t frameNotemp = 0;

    //----------------------------------------------------------------------------------------------

    // run indefinitely for UDP receiving and sending back
    while (true)
    {

        int len = recvfrom(sock, buffer, sizeof(buffer), 0,
                           (struct sockaddr *)&client_address,
                           &client_address_len);
        portnum = ntohs(client_address.sin_port);
        // printf("received from client %s port %d \n", inet_ntoa(client_address.sin_addr),portnum);
        // printf("received length is :------------------%d\n",len );

        if (len == FrameLength)
        {
            if (portnum == 3001) // mux3
            {
                ++printcycle;
                if (clock_gettime(CLOCK_REALTIME, &tp) == 0)
                {
                    localDCtime = tp.tv_sec * 1000000000 + tp.tv_nsec - 946656000000000000 - 28800000000000;
                    memcpy(&frameDCtime, &buffer[8], 8);
                    // printf("local linux DCtime is:%lu\n", localDCtime);
                    printf("mux3 frame tc    DCtime is:%lu\n", frameDCtime);
                    int32_t delt, delt0;

                    // dT = frameDCtime - localDCtime;
                    delt = (frameDCtime / 1000000) - (localDCtime / 1000000);
                    // printf("the deviation is: %d\n", delt);
                    printf("mux3 The cycle is %d\n", printcycle);
                    if (compare)
                    {
                        delt0 = delt;
                        compare = false;
                    }
                    if (printcycle == 5000)
                    {
                        printf("mux3 printcyle==5000\n"); // for debug
                        fdmux3 = fopen("/home/super/mux3_time_compare.log", "a");
                        if (fdmux3 == NULL)
                            printf("mux3 open fdmux3 failure!\n");
                        else
                        {
                            time(&rawtime3);
                            rawtimeinfo3 = localtime(&rawtime3);

                            fprintf(fdmux3, "Current time is %s\n", asctime(rawtimeinfo3));

                            fprintf(fdmux3, "local linux DCtime is:%lu nanoseconds\n", localDCtime);
                            fprintf(fdmux3, "frame tc    DCtime is:%lu nanoseconds\n", frameDCtime);
                            fprintf(fdmux3, "the delt  is: %d millionseconds\n", delt);
                            fprintf(fdmux3, "the delt0 is: %d millionseconds\n", delt0);
                            fprintf(fdmux3, " dT is:%" PRId64 " nanoseconds\n", dT);
                        }
                        printcycle = 0;

                        if (abs(delt - delt0) >= 2)
                        {
                            dT = (int64_t)delt * 1000000;
                            delt0 = delt;
                            printf(" mux3 dT is:%" PRId64 " nanoseconds\n", dT);
                            if (fdmux3 != NULL)
                                fprintf(fdmux3, "delt0 changed!\n");
                        }
                        uint64_t frameDCtime11 = 0;
                        uint64_t frameDCtime21 = 0;
                        memcpy(&frameDCtime11, &buffer[8], 8);
                        frameDCtime21 = frameDCtime11 - dT;
                        if (fdmux3 != NULL)
                        {
                            fprintf(fdmux3, "After adjust DCtime is:%" PRId64 " nanoseconds\n", frameDCtime21);

                            fprintf(fdmux3, "\n");

                            fclose(fdmux3);
                        }
                    }
                }
                else
                {
                    memcpy(&frameDCtime, &buffer[8], 8);
                    fdmux3 = fopen("/home/super/mux3_time_compare.log", "a");
                    fprintf(fdmux3, "frame tc    DCtime is:%lu nanoseconds\n", frameDCtime);
                    fprintf(fdmux3, "clock_gettime(CLOCK_REALTIME) return nonzero\n");

                    fclose(fdmux3);
                }
                memcpy(&middlecalc, &buffer[0], 8);
                printf("mux3 received package number:%lu\n", (uint64_t)middlecalc);

                if (print_DC5140_deviation)
                {
                    frameDCtime5140[i_DC5140] = frameDCtime;
                    i_DC5140++;
                    if (i_DC5140 == 2)
                        i_DC5140 = 0;
                    if (!firstPack && abs(frameDCtime5140[0] - frameDCtime5140[1]) != 6000000)
                    {

                        memcpy(&frameNotemp, &buffer[0], 8);
                        fdmux_dc5140 = fopen("/home/super/mux3_dc.log", "a");

                        time(&rawtime3);
                        rawtimeinfo3 = localtime(&rawtime3);
                        fprintf(fdmux_dc5140, "Current time is %s\n", asctime(rawtimeinfo3));
                        fprintf(fdmux_dc5140, "Received frame No. is:%lu \n", frameNotemp);
                        fprintf(fdmux_dc5140, "frame twincat DC time devation != 6ms per frame !\n");
                        fprintf(fdmux_dc5140, "Received TwincatDC Time n-1 is:%lu \n", frameDCtime5140[0]);
                        fprintf(fdmux_dc5140, "Received TwincatDC Time n is:  %lu \n", frameDCtime5140[1]);
                        fprintf(fdmux_dc5140, "\n");

                        fclose(fdmux_dc5140);
                    }
                }

                if (firstPack)
                {
                    packnum = middlecalc; // middlecalc is the received package number. packnum is the wanted pack number.
                    firstPack = false;
                }

                memcpy(&buffer_send[0], &packnum, 8);
                memcpy(&buffer_send[8], &middlecalc, 8);

                if (abs(packnum - middlecalc) > 0)
                {
                    if (sendto(sock, buffer_send, sizeof(buffer_send), 0, (struct sockaddr *)&client_address, sizeof(client_address)) != 16)

                        printf("mux3 send to Mux error!\n");
                    else
                        printf("mux3 send back received package No. %lu to MUX OK!-----------------\n", (uint64_t)middlecalc);
                }

                if (packnum != middlecalc)
                {
                    fdmux = fopen("/home/super/mux_3.log", "a");

                    // printf("missing package :%lu\n",packnum);
                    // printf("received package number:%lu\n",(uint64_t)middlecalc );
                    fprintf(fdmux, "\n");
                    fprintf(fdmux, "********missing package:%lu\n", packnum);
                    fprintf(fdmux, "received package number:%lu******\n", (uint64_t)middlecalc);

                    missedpack[index_missed] = packnum;      // save missed packet number
                    receivedpack[index_missed] = middlecalc; // save received packet number

                    packnum = middlecalc;

                    memcpy(&dwDataTime, &buffer[8], 8);

                    struct tm *info;
                    info = GetTimeAndDate((946656000000000000 + 28800000000000 + dwDataTime) / 1000000);
                    // printf("Current local time and date: %s", asctime(info));
                    fprintf(fdmux, "Current lcoal time and date:%s\n", asctime(info));

                    // int Reminder = dwDataTime%1000000;

                    // printf(" milliseconds:%d\n", Reminder);
                    // fprintf(fdmux, "milliseconds:%d\n",Reminder );

                    // 2nd time resent lossing packets with very short time disturbance

                    // fprintf(fdmux,"------------current index_missed is: %lu-----------------\n",index_missed);
                    // fprintf(fdmux,"------------missedpack[0] is: %lu---------receivedpack[0] is: %lu--------\n",missedpack[0],receivedpack[0]);
                    // fprintf(fdmux,"------------missedpack[1] is: %lu---------receivedpack[1] is: %lu--------\n",missedpack[1],receivedpack[1]);

                    if (first_missing)
                        first_missing = false;

                    if (!first_missing)
                    {

                        if (index_missed == 0)
                        {
                            if (abs(missedpack[0] - missedpack[1]) < 10)
                            {
                                memcpy(&buffer_send[0], &missedpack[1], 8);
                                memcpy(&buffer_send[8], &receivedpack[1], 8);
                                if (sendto(sock, buffer_send, sizeof(buffer_send), 0, (struct sockaddr *)&client_address, sizeof(client_address)) != 16)

                                    fprintf(fdmux, "2nd time sent missing packnum to Mux error!\n");
                                else
                                    fprintf(fdmux, "2nd time sent back received package No. %lu to MUX OK!-----------------\n", (uint64_t)middlecalc);
                            }
                        }

                        if (index_missed == 1)
                        {
                            if (abs(missedpack[1] - missedpack[0]) < 10)
                            {
                                memcpy(&buffer_send[0], &missedpack[0], 8);
                                memcpy(&buffer_send[8], &receivedpack[0], 8);
                                if (sendto(sock, buffer_send, sizeof(buffer_send), 0, (struct sockaddr *)&client_address, sizeof(client_address)) != 16)

                                    fprintf(fdmux, "2nd time sent missing packnum to Mux error!\n");
                                else
                                    fprintf(fdmux, "2nd time sent back received package No. %lu to MUX OK!-----------------\n", (uint64_t)middlecalc);
                            }
                        }
                    }

                    fclose(fdmux);

                    index_missed++;

                    if (index_missed == 2)
                        index_missed = 0;
                }

                packnum++; // control the send and resend of frame
            }

            if (portnum == 3002) // mux3
            {
                memcpy(&middlecalc, &buffer[0], 8);
                // printf("resended by Mux package number:%lu\n",(uint64_t)middlecalc );

                fdmux = fopen("/home/super/mux_3.log", "a");
                fprintf(fdmux, "received MUX resent package number:%lu\n", (uint64_t)middlecalc);
                fclose(fdmux);
            }

            if (pack_cnt == (MAX))
            {

                pack_cnt = 0;
                pthread_mutex_lock(&lock_x);
                bData_ready = true;
                // swap(&ptr_write,&ptr_read);
                memcpy(&ptr_write[0], &ptr_read[0], DataLength);
                fdmux = fopen("/home/super/mux3.log", "a");
                fprintf(fdmux, "data ready to share with Java!\n");
                fclose(fdmux);
                pthread_mutex_unlock(&lock_x);
            }

            /*2020-322 adjust twincatDC time*/
            if (1 > 0)
            {
                uint64_t frameDCtime1 = 0;
                uint64_t frameDCtime2 = 0;
                memcpy(&frameDCtime1, &buffer[8], 8);
                frameDCtime2 = frameDCtime1 - dT;
                memcpy(&buffer[8], &frameDCtime2, 8);
                printf("mux3 SHM DC Time is adjusted!\n");
                if (print_DC5140_deviation)
                {
                    frameadjusttime5140[i_DC5140] = frameDCtime2;
                    i_adjust5140++;
                    if (i_adjust5140 == 2)
                        i_adjust5140 = 0;
                    if (!firstPack && abs(frameadjusttime5140[0] - frameadjusttime5140[1]) != 6000000)
                    {
                        memcpy(&frameNotemp, &buffer[0], 8);
                        fdmux_dc5140 = fopen("/home/super/mux3_dc.log", "a");

                        time(&rawtime3);
                        rawtimeinfo3 = localtime(&rawtime3);
                        fprintf(fdmux_dc5140, "Current time is %s\n", asctime(rawtimeinfo3));
                        fprintf(fdmux_dc5140, "frame No. write to SHM is:%lu \n", frameNotemp);
                        fprintf(fdmux_dc5140, "frame DC time write to SHM devation != 6ms per frame !\n");
                        fprintf(fdmux_dc5140, "DC write to SHM Time n-1 is:%lu \n", frameadjusttime5140[0]);
                        fprintf(fdmux_dc5140, "DC write to SHM  Time n  is:%lu \n", frameadjusttime5140[1]);
                        fprintf(fdmux_dc5140, "\n");

                        fclose(fdmux_dc5140);
                    }
                }
            }

            /*adjust DC time End*/

            uint32_t offset = pack_cnt * FrameLength;
            memcpy(&ptr_read[0] + offset, &buffer[0], FrameLength);

            pack_cnt++; // no matter received package is resent or normal frames. just increase it.
        }
    }

    return 0;
}
