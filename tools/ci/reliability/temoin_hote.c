// BOUCHAUD_TEMOIN_HOTE_SMP8_V1 -- temoin hote du banc SMP8 local (diagnostic).
//
// Un fil par CPU hote, epingle, qui dort jusqu'a une echeance absolue toutes
// les 1 ms et note son RETARD de reveil. Sur un CPU hote inactif, un retard de
// plusieurs millisecondes ne peut venir que d'en dessous (l'hyperviseur L0 de
// WSL2 retire le vCPU) : temps vole INVISIBLE pour /proc/stat comme pour
// kvm-steal-time dans l'invite. Mesure du 8 decembre 2026 : jusqu'a 15 ms.
// Charge ~0,1 % par CPU. Sortie a SIGTERM : resume par CPU, puis chaque retard
// > 3 ms date (CLOCK_REALTIME) pour le croiser avec le journal de l'invite.
// N'intervient dans AUCUN verdict.
#define _GNU_SOURCE
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static volatile int fin;
typedef struct { int cpu; int n; double t[4096]; double r[4096]; double pire; } T;
static double s(struct timespec a){return a.tv_sec+a.tv_nsec/1e9;}
static void *fil(void*p){T*x=p;cpu_set_t c;CPU_ZERO(&c);CPU_SET(x->cpu,&c);pthread_setaffinity_np(pthread_self(),sizeof c,&c);
 struct timespec nx,now,rt;clock_gettime(CLOCK_MONOTONIC,&nx);
 while(!fin){nx.tv_nsec+=1000000;if(nx.tv_nsec>=1000000000){nx.tv_nsec-=1000000000;nx.tv_sec++;}
  clock_nanosleep(CLOCK_MONOTONIC,TIMER_ABSTIME,&nx,0);clock_gettime(CLOCK_MONOTONIC,&now);
  double r=(s(now)-s(nx))*1e3; if(r>x->pire)x->pire=r;
  if(r>3&&x->n<4096){clock_gettime(CLOCK_REALTIME,&rt);x->t[x->n]=s(rt);x->r[x->n]=r;x->n++;}
  if(r>1)nx=now;}
 return 0;}
static void arret(int g){(void)g;fin=1;}
int main(int c,char**v){signal(SIGTERM,arret);signal(SIGINT,arret);int n=c-1;static T x[64];pthread_t th[64];
 for(int i=0;i<n;i++){x[i].cpu=atoi(v[i+1]);pthread_create(&th[i],0,fil,&x[i]);}
 for(int i=0;i<n;i++)pthread_join(th[i],0);
 for(int i=0;i<n;i++){printf("TEMOIN cpu=%d retards_gt3ms=%d pire_ms=%.2f\n",x[i].cpu,x[i].n,x[i].pire);
  for(int k=0;k<x[i].n;k++)printf("RETARD %.3f cpu=%d ms=%.2f\n",x[i].t[k],x[i].cpu,x[i].r[k]);}}
