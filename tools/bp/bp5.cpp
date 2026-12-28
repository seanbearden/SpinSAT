// Referee check: is the paper's planted family (Barthel et al., ratio 4.3, p0 = 0.08) easy for message passing?
// Belief propagation on the posterior of the hidden assignment, round the marginals, finish with WalkSAT.
// The generator is copied from clause-weighting-2026-12-27/bench.cpp (family "planted"), so (n, inst) names the same formula.
// usage: bp MODE N INST0 INST1 [SWEEPS] [FLIPCAP_PER_N]
//   MODE: bayes  = clause weights from the generator's p0 (w3 = p0, w2 = p1/3, w1 = p2/3, w0 = 0)
//         sat    = uniform measure over solutions (w1 = w2 = w3 = 1, w0 = 0); needs no knowledge of p0
//         ws     = WalkSAT alone from a random start (baseline)
// row: mode n inst sweeps(all tries) overlap_after_bp unsat_after_rounding flips solved bp_seconds(cumulative) total_seconds tries
// A start is retried (first mirrored, then a new seed) when rounding leaves more than 2% of the clauses violated.
#include <time.h>
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <cstdlib>
#include <string>
#include <vector>
using namespace std;
struct Rng{uint64_t s[4];static uint64_t sm(uint64_t&x){uint64_t z=(x+=0x9e3779b97f4a7c15ull);z=(z^(z>>30))*0xbf58476d1ce4e5b9ull;z=(z^(z>>27))*0x94d049bb133111ebull;return z^(z>>31);}
 Rng(uint64_t x){for(auto&a:s)a=sm(x);}static uint64_t r(uint64_t x,int k){return(x<<k)|(x>>(64-k));}
 uint64_t next(){uint64_t R=r(s[1]*5,7)*9,t=s[1]<<17;s[2]^=s[0];s[3]^=s[1];s[1]^=s[2];s[0]^=s[3];s[2]^=t;s[3]=r(s[3],45);return R;}
 double u(){return(next()>>11)*0x1.0p-53;}uint32_t below(uint32_t n){return((next()>>32)*(uint64_t)n)>>32;}};
struct F{int n,m;vector<int>v;vector<int8_t>q;vector<int8_t>hid;};
static double cpu(){timespec t;clock_gettime(CLOCK_THREAD_CPUTIME_ID,&t);return t.tv_sec+1e-9*t.tv_nsec;}
static double L1=0,L2=0,L3=0;static double W1=0,W2=0,W3=0,RATIO=0,SHUF=0;static bool PL=true;
// identical to planted-advantage-2026-12-27/bench2.cpp's gen(): families b:<p0>:<ratio>:<lambda> and t:<p0>:<p1>:<p2>:<ratio>
F gen(const string&fam,int n,uint64_t inst){F f;f.n=n;
 if(fam.rfind("file:",0)==0){ // plain DIMACS, 3 literals a clause; comments (some hold the hidden solution) are skipped unread
  FILE*fp=fopen(fam.c_str()+5,"r");if(!fp){fprintf(stderr,"cannot open %s\n",fam.c_str()+5);exit(2);}char*line=nullptr;size_t cap=0;int M=0,x[4];
  while(getline(&line,&cap,fp)>0){if(line[0]=='c'||line[0]=='%'||line[0]=='0')continue;if(line[0]=='p'){sscanf(line,"p cnf %d %d",&f.n,&M);continue;}
   int k=sscanf(line,"%d %d %d %d",x,x+1,x+2,x+3);if(k<1)continue;if(k==3&&x[2]==0){x[2]=x[1];x[3]=0;k=4;} // a 2-literal clause (4 of the 270 competition files have one): repeat its last literal
   if(k!=4||x[3]!=0){fprintf(stderr,"%s: a clause without exactly 3 literals: %s",fam.c_str()+5,line);exit(3);}
   for(int j=0;j<3;j++){f.v.push_back(abs(x[j])-1);f.q.push_back(x[j]>0?1:-1);}}
  free(line);fclose(fp);f.m=f.v.size()/3;f.hid.assign(f.n,1);return f;}
 bool pl=fam=="planted";double a=4.3,p0=.08,lam=0;
 if(fam.rfind("b:",0)==0){pl=1;sscanf(fam.c_str()+2,"%lf:%lf:%lf",&p0,&a,&lam);}
 double P1=-1;if(fam.rfind("t:",0)==0){pl=1;double P2;sscanf(fam.c_str()+2,"%lf:%lf:%lf:%lf",&p0,&P1,&P2,&a);}
 if(fam.rfind("u:",0)==0){pl=0;a=atof(fam.c_str()+2);}
 double f1=P1>=0?3*P1:(1-4*p0)/2;             // probability that exactly one literal is false under the hidden assignment
 W3=(1-lam)*p0+lam/7;W2=((1-lam)*f1+lam*3/7)/3;W1=((1-lam)*(1-p0-f1)+lam*3/7)/3;if(!pl)W1=W2=W3=1./7;PL=pl;RATIO=a;
 f.m=lround(a*n);
 uint64_t h=1469598103934665603ull;for(char c:fam)h=(h^c)*1099511628211ull;Rng r(h^(inst*1000003ull+n));
 vector<int8_t>hid(n);for(auto&x:hid)x=r.next()>>63?1:-1;f.hid=hid;
 for(int i=0;i<f.m;i++){int a[3];do{for(int&x:a)x=r.below(n);}while(a[0]==a[1]||a[0]==a[2]||a[1]==a[2]);int fc;
  if(pl){double u=r.u();if(lam>0&&r.u()<lam){fc=u<1./7?0:u<4./7?1:2;}else fc=u<p0?0:u<p0+(P1>=0?3*P1:(1-4*p0)/2)?1:2;int off=r.below(3);bool w[3]={};if(fc==1)w[off]=1;if(fc==2){w[0]=w[1]=w[2]=1;w[off]=0;}
   for(int k=0;k<3;k++){f.v.push_back(a[k]);f.q.push_back(w[k]?-hid[a[k]]:hid[a[k]]);}}
  else for(int k=0;k<3;k++){f.v.push_back(a[k]);f.q.push_back(r.next()>>63?1:-1);}}
 return f;}
static int unsat(const F&f,const vector<int8_t>&s){int u=0;for(int m=0;m<f.m;m++){bool ok=0;for(int k=0;k<3;k++)ok|=s[f.v[3*m+k]]==f.q[3*m+k];u+=!ok;}return u;}
// WalkSAT (SKC): free move if a variable breaks nothing, else random with probability noise, else least breaks
struct WS{const F&f;Rng rng;vector<int>st,occ;vector<int8_t>&s;vector<uint8_t>nt;vector<int>un,up;uint64_t flips=0;
 WS(const F&f,vector<int8_t>&s,uint64_t seed):f(f),rng(seed),s(s){int n=f.n,m=f.m;st.assign(n+1,0);for(int x:f.v)st[x+1]++;for(int i=0;i<n;i++)st[i+1]+=st[i];occ.resize(3*m);auto c=st;for(int i=0;i<3*m;i++)occ[c[f.v[i]]++]=i;
  nt.assign(m,0);up.assign(m,-1);for(int c2=0;c2<m;c2++){for(int k=0;k<3;k++)nt[c2]+=s[f.v[3*c2+k]]==f.q[3*c2+k];if(!nt[c2]){up[c2]=un.size();un.push_back(c2);}}}
 int brk(int x){int b=0;for(int j=st[x];j<st[x+1];j++){int i=occ[j];if(f.q[i]==s[x]&&nt[i/3]==1)b++;}return b;}
 void flip(int x){flips++;s[x]=-s[x];for(int j=st[x];j<st[x+1];j++){int i=occ[j],c=i/3;if(f.q[i]==s[x]){if(nt[c]==0){int u=un.back(),z=up[c];un[z]=u;up[u]=z;un.pop_back();up[c]=-1;}nt[c]++;}else{nt[c]--;if(nt[c]==0){up[c]=un.size();un.push_back(c);}}}}
 bool run(uint64_t cap,double noise){while(un.size()&&flips<cap){int c=un[rng.below(un.size())];int b[3],best=0;for(int k=0;k<3;k++){b[k]=brk(f.v[3*c+k]);if(b[k]<b[best])best=k;}
   int pick;if(b[best]==0)pick=best;else if(rng.u()<noise)pick=rng.below(3);else pick=best;flip(f.v[3*c+pick]);}return un.empty();}};
int main(int argc,char**argv){if(argc<6){fprintf(stderr,"usage: bp4 FAMILY MODE N INST0 INST1 [SWEEPS] [FLIPCAP_PER_N]\n");return 1;}
 string fam=argv[1];argv++;argc--;string mode=argv[1];int n=atoi(argv[2]);int i0=atoi(argv[3]),i1=atoi(argv[4]);int maxsw=argc>5?atoi(argv[5]):300;double capn=argc>6?atof(argv[6]):1000;
 double damp=getenv("DAMP")?atof(getenv("DAMP")):0.3;
 int maxtry=getenv("TRIES")?atoi(getenv("TRIES")):6;
 for(int inst=i0;inst<i1;inst++){F f=gen(fam,n,inst);n=f.n;int m=f.m;double t0=cpu();vector<int8_t>s(n);int sweeps=0,totsw=0;double ov=0;double tbp=0;int tries=0;bool ok=false;int u0=0;uint64_t flips=0;
 for(int tr=0;tr<maxtry&&!ok;tr++){tries++;Rng rng(977*inst+31+n+7919*(tr/2));double sgn=(tr%2)?-1:1; // odd tries mirror the previous start
  if(mode=="ws"){for(auto&x:s)x=rng.next()>>63?1:-1;}
  else{double w0=0,w1,w2,w3;if(mode=="bayes"){w3=W3;w2=W2;w1=W1;}else if(mode=="em"){ // blind: weights learned from the formula alone by expectation maximisation; the starts below are the same for every formula
     static const double ST[3][3]={{.17,.15,.01},{.10,.10,.40},{1./7,1./7,1./7}};const double*g=ST[(tr/2)%3];w1=g[0];w2=g[1];w3=g[2];}else{w1=w2=w3=1;}
   vector<double>h(3*m),H(n,0.0),a(3*m);for(auto&x:h)x=sgn*0.1*(rng.u()-.5);for(int e=0;e<3*m;e++)H[f.v[e]]+=h[e];
   for(sweeps=1;sweeps<=maxsw;sweeps++){
    for(int e=0;e<3*m;e++){double g=f.q[e]*(H[f.v[e]]-h[e]);a[e]=1/(1+exp(-g));}   // P(literal e true) without its own clause
    double dmax=0;
    if(mode=="em"&&sweeps>10&&sweeps%3==0){double S1=0,S2=0,S3=0;for(int c=0;c<m;c++){double x=a[3*c],y=a[3*c+1],z=a[3*c+2];
      double p1=w1*(x*(1-y)*(1-z)+(1-x)*y*(1-z)+(1-x)*(1-y)*z),p2=w2*(x*y*(1-z)+x*(1-y)*z+(1-x)*y*z),p3=w3*x*y*z,Z=p1+p2+p3+1e-300;S1+=p1/Z;S2+=p2/Z;S3+=p3/Z;}
      w1=max(S1/m/3,1e-6);w2=max(S2/m/3,1e-6);w3=max(S3/m,1e-6);L1=w1;L2=w2;L3=w3;}
    for(int c=0;c<m;c++){double nw[3];for(int k=0;k<3;k++){double x=a[3*c+(k+1)%3],y=a[3*c+(k+2)%3];
      double mT=w1*(1-x)*(1-y)+w2*(x*(1-y)+(1-x)*y)+w3*x*y,mF=w0*(1-x)*(1-y)+w1*(x*(1-y)+(1-x)*y)+w2*x*y;
      double hn=f.q[3*c+k]*log((mT+1e-300)/(mF+1e-300));if(hn>30)hn=30;if(hn<-30)hn=-30;hn=(1-damp)*hn+damp*h[3*c+k];double d=fabs(hn-h[3*c+k]);if(d>dmax)dmax=d;nw[k]=hn;}
     for(int k=0;k<3;k++)a[3*c+k]=nw[k];}
    // a[] now holds the new messages; rebuild the fields
    fill(H.begin(),H.end(),0.0);for(int e=0;e<3*m;e++){h[e]=a[e];H[f.v[e]]+=h[e];}
    if(getenv("TRACE")&&(sweeps%10==0)){long o=0;double mg=0;for(int i=0;i<n;i++){o+=(H[i]>0?1:-1)*f.hid[i];mg+=fabs(tanh(H[i]/2));}fprintf(stderr,"sweep %d dmax %.3g overlap %.4f mag %.4f\n",sweeps,dmax,(double)o/n,mg/n);}
    if(dmax<1e-4&&sweeps>20)break;}
   long o=0;for(int i=0;i<n;i++){s[i]=H[i]>0?1:H[i]<0?-1:(rng.next()>>63?1:-1);o+=s[i]*f.hid[i];}ov=(double)o/n;tbp=cpu()-t0;}
  totsw+=sweeps;u0=unsat(f,s);
  // a start that ran away from the hidden assignment leaves thousands of violated clauses: skip the finish and try again
  if(mode!="ws"&&u0>0.02*m&&tr+1<maxtry)continue;
  WS w(f,s,1234567+inst+tr);ok=w.run((uint64_t)(capn*n),0.5);if(ok)ok=unsat(f,s)==0;flips+=w.flips;if(mode=="ws")break;}
  printf("%s %s %d %d %d %.4f %d %llu %d %.3f %.3f %d %.3f %.3f %.3f\n",fam.c_str(),mode.c_str(),n,inst,totsw,ov,u0,(unsigned long long)flips,(int)ok,tbp,cpu()-t0,tries,L1,L2,L3);fflush(stdout);
  if(const char*dm=getenv("DUMP"))if(ok){FILE*o=fopen(dm,"a");fprintf(o,"%s",fam.c_str());for(int i=0;i<n;i++)fprintf(o," %d",s[i]>0?i+1:-(i+1));fprintf(o,"\n");fclose(o);}}
 return 0;}
